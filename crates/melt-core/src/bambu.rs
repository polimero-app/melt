//! Bambu Lab LAN profile validation and authenticated LAN transports.

use std::{
    io::{self, Read, Write},
    net::{IpAddr, TcpStream},
    str::FromStr,
    time::{Duration, Instant},
};

use openssl::ssl::SslStream;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::trace::{SharedTracer, next_tracer_generation};

mod authorization;
mod camera_manager;
mod camera_negotiation;
mod capabilities;
mod discovery;
mod error_catalogue;
mod firmware;
mod hms;
mod identity;
mod mapping;
mod model_defaults;
mod names;
mod package;
mod presence;
mod public_catalogue;
mod quirks;
mod rtsp;
mod transport;
mod tunnel;
mod workflow;

pub use crate::rtsp::{H264AccessUnit, H264Stream};
pub use authorization::{
    AuthorizationEvidenceKind, AuthorizationObservation, AuthorizationResolution,
    resolve_authorization,
};
pub use camera_manager::{
    CameraFrame, CameraFrameKind, CameraManager, CameraOwnerStatus, CameraOwnerTransport,
    CameraSubscription, H264Parameters,
};
pub use camera_negotiation::{CameraSelection, CameraSelectionSource, select_camera_transport};
pub use capabilities::{CapabilityObservations, ObservationSource, Observed, ReportKind};
pub use discovery::{DISCOVERY_WINDOW, DiscoveredPrinter, DiscoveryError, discover};
pub use firmware::{
    FirmwareInventory, FirmwareModule, FirmwareVersion, merge_history_report,
    merge_public_catalogue_report,
};
pub use identity::{
    CanonicalModel, ModelConflict, ModelDetection, ModelEntry, ModelIdentity, ModelSource, detect,
    models,
};
pub use mapping::{
    AmsSlot, FilamentAssignment, FilamentMapping, MappingStatus, reconcile_filaments,
};
pub use model_defaults::ModelDefaults;
pub use names::{JobNames, NameError, derive_job_names, validate_remote_filename};
pub use package::{
    FilamentRequirement, PackageError, PackageIssue, PackageIssueSeverity, PlateManifest,
    PlateObject, PrintPackage, inspect_print_package,
};
pub use presence::{PresenceCache, PrinterPresence};
pub use public_catalogue::{
    PublicCatalogueError, PublicFirmwareRelease, fetch_public_firmware,
    parse_public_firmware_version, public_catalogue_url,
};
pub use quirks::{
    Qualification as QuirkQualification, QuirkEffect, QuirkEntry, RegistryIssue,
    applicable as applicable_quirks, matching as matching_quirks, registry as quirk_registry,
    validate_registry as validate_quirk_registry,
};
pub use transport::{Client, DeviceAction, Error as TransportError, JobStartOptions};
pub use workflow::{PrintPreflight, PrintStage, PrintStageEvent, preflight_print_package};

pub const MQTT_PORT: u16 = 8883;
pub const MQTT_USERNAME: &str = "bblp";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const CAMERA_PORT: u16 = 6000;
const CAMERA_AUTH_SIZE: usize = 80;
const CAMERA_FRAME_HEADER_SIZE: usize = 16;
const CAMERA_MAX_FRAME_SIZE: u32 = 1 << 20;
const JPEG_START_OF_IMAGE: [u8; 2] = [0xFF, 0xD8];
const MJPEG_BOUNDARY: &str = "frame";

#[derive(Clone, Debug)]
pub struct Profile {
    host: String,
    serial: String,
    model: String,
    insecure: bool,
    timeout: Duration,
    tracer: Option<SharedTracer>,
    tracer_generation: u64,
}

impl Profile {
    pub fn new(
        host: impl Into<String>,
        serial: impl Into<String>,
        insecure: bool,
    ) -> Result<Self, ProfileError> {
        Self::with_timeout(host, serial, insecure, DEFAULT_TIMEOUT)
    }

    pub fn with_timeout(
        host: impl Into<String>,
        serial: impl Into<String>,
        insecure: bool,
        timeout: Duration,
    ) -> Result<Self, ProfileError> {
        let host = host.into();
        let serial = serial.into();
        validate_profile(&host, &serial)?;
        if timeout.is_zero() {
            return Err(ProfileError::InvalidTimeout);
        }
        Ok(Self {
            host,
            serial,
            model: String::new(),
            insecure,
            timeout,
            tracer: None,
            tracer_generation: 0,
        })
    }

    pub fn with_tracer(mut self, tracer: SharedTracer) -> Self {
        self.tracer = Some(tracer);
        self.tracer_generation = next_tracer_generation();
        self
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into().trim().to_owned();
        self
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn model_family(&self) -> ModelFamily {
        ModelFamily::from_model(&self.model)
    }

    pub fn default_capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities::for_model(&self.model)
    }

    pub fn insecure(&self) -> bool {
        self.insecure
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub fn mqtt_endpoint(&self) -> String {
        mqtt_endpoint(&self.host)
    }

    pub fn mqtt_topics(&self) -> MqttTopics {
        MqttTopics::for_serial(&self.serial)
    }

    pub(crate) fn connection_identity(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> [u8; 32] {
        let mut identity = Sha256::new();
        for component in [
            self.host.as_str(),
            self.serial.as_str(),
            self.model.as_str(),
            if self.insecure { "insecure" } else { "pinned" },
            fingerprint.unwrap_or_default(),
            access_code.unwrap_or_default(),
        ] {
            identity.update(component.len().to_be_bytes());
            identity.update(component.as_bytes());
        }
        identity.update(self.timeout.as_nanos().to_be_bytes());
        identity.update(self.tracer_generation.to_be_bytes());
        identity.finalize().into()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelFamily {
    A1,
    A2,
    P1,
    P2,
    X1,
    X2,
    H2,
    #[default]
    Unknown,
}

impl ModelFamily {
    pub fn from_model(model: &str) -> Self {
        let model = model
            .trim()
            .to_ascii_uppercase()
            .replace(['-', '_', ' '], "");
        if model.starts_with("A1") {
            Self::A1
        } else if model.starts_with("A2") {
            Self::A2
        } else if model.starts_with("P1") {
            Self::P1
        } else if model.starts_with("P2") {
            Self::P2
        } else if model.starts_with("X1") {
            Self::X1
        } else if model.starts_with("X2") {
            Self::X2
        } else if model.starts_with("H2") {
            Self::H2
        } else {
            Self::Unknown
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthorizationMode {
    #[default]
    Unknown,
    DeveloperMode,
    SigningRequired,
    ConflictingEvidence,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CameraTransport {
    #[default]
    Unknown,
    MjpegTls,
    RtspsH264,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageTransport {
    #[default]
    Unknown,
    Ftps,
    Tunnel6000,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageVolume {
    SdCard,
    Emmc,
    UsbDisk,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BedLevelingSupport {
    #[default]
    Unknown,
    Unsupported,
    Toggle,
    AutomaticOrToggle,
}

/// Model-derived hints. Live observations may refine these values, but an
/// unknown model deliberately remains unknown instead of over-advertising.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeCapabilities {
    pub identity: ModelIdentity,
    /// Which LAN channel named the printer.
    pub model_source: ModelSource,
    /// Lower-trust channels that named a different model. Advisory only.
    pub model_conflicts: Vec<ModelConflict>,
    pub firmware: FirmwareInventory,
    pub observations: CapabilityObservations,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_defaults: Option<ModelDefaults>,
    pub model_family: ModelFamily,
    pub authorization: AuthorizationMode,
    pub authorization_resolution: AuthorizationResolution,
    pub camera: CameraTransport,
    pub storage_transport: StorageTransport,
    pub storage_volumes: Vec<StorageVolume>,
    pub extruder_count: Option<u8>,
    pub ams_supported: Option<bool>,
    pub mqtt_alive_supported: Option<bool>,
    pub send_to_storage_supported: Option<bool>,
    pub flow_calibration_supported: Option<bool>,
    pub timelapse_supported: Option<bool>,
    pub ams_humidity_supported: Option<bool>,
    pub bed_leveling: BedLevelingSupport,
    pub nozzle_temperature_range: Option<[i32; 2]>,
    pub bed_temperature_range: Option<[i32; 2]>,
    pub firmware_version: Option<String>,
}

impl RuntimeCapabilities {
    pub fn for_model(model: &str) -> Self {
        Self::for_identity(ModelIdentity::parse(model))
    }

    /// Derives the model-dependent defaults from an already-resolved identity.
    /// Routing keys off the canonical model rather than the raw string, which
    /// may be a `model_id` such as `C12` that says nothing on its own.
    pub fn for_identity(identity: ModelIdentity) -> Self {
        let model_defaults = ModelDefaults::for_identity(&identity);
        let default_bool = |field| model_defaults.as_ref()?.values.get(field)?.as_bool();
        let default_range = |field| {
            serde_json::from_value(model_defaults.as_ref()?.values.get(field)?.clone()).ok()
        };
        let bed_leveling = match model_defaults
            .as_ref()
            .and_then(|defaults| defaults.values.get("support_bed_leveling"))
            .and_then(serde_json::Value::as_u64)
        {
            Some(0) => BedLevelingSupport::Unsupported,
            Some(1) => BedLevelingSupport::Toggle,
            Some(2) => BedLevelingSupport::AutomaticOrToggle,
            _ => BedLevelingSupport::Unknown,
        };
        let model_family = identity.family;
        let (camera, storage_transport, storage_volumes, extruder_count) = match model_family {
            // Bambu Studio's profiles for P1P, P1S, A1, A1 mini and A2L keep
            // `ipcam.liveview.local` at "local", the port-6000 transport, in
            // every firmware block. A live advertisement or probe outranks it.
            ModelFamily::A1 | ModelFamily::A2 | ModelFamily::P1 => (
                CameraTransport::MjpegTls,
                StorageTransport::Ftps,
                vec![StorageVolume::SdCard],
                Some(1),
            ),
            ModelFamily::X1 => (
                CameraTransport::RtspsH264,
                StorageTransport::Ftps,
                vec![StorageVolume::SdCard],
                Some(1),
            ),
            ModelFamily::P2 | ModelFamily::X2 | ModelFamily::H2 => (
                CameraTransport::RtspsH264,
                StorageTransport::Tunnel6000,
                vec![StorageVolume::Emmc, StorageVolume::UsbDisk],
                match identity.canonical {
                    CanonicalModel::H2D | CanonicalModel::H2DPro => Some(2),
                    CanonicalModel::H2C | CanonicalModel::X2D => None,
                    _ => Some(1),
                },
            ),
            ModelFamily::Unknown => (
                CameraTransport::Unknown,
                StorageTransport::Unknown,
                Vec::new(),
                None,
            ),
        };
        Self {
            identity,
            model_source: ModelSource::default(),
            model_conflicts: Vec::new(),
            firmware: FirmwareInventory::default(),
            observations: CapabilityObservations::default(),
            model_family,
            authorization: AuthorizationMode::Unknown,
            authorization_resolution: AuthorizationResolution::default(),
            camera,
            storage_transport,
            storage_volumes,
            extruder_count,
            ams_supported: (model_family != ModelFamily::Unknown).then_some(true),
            mqtt_alive_supported: None,
            send_to_storage_supported: default_bool("support_send_to_sd"),
            flow_calibration_supported: default_bool("support_flow_calibration"),
            timelapse_supported: default_bool("support_timelapse"),
            ams_humidity_supported: default_bool("support_ams_humidity"),
            bed_leveling,
            nozzle_temperature_range: default_range("nozzle_temp_range"),
            bed_temperature_range: default_range("bed_temp_range"),
            firmware_version: None,
            model_defaults,
        }
    }

    pub(crate) fn effective_print(
        &self,
        print: &serde_json::Map<String, serde_json::Value>,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut effective: serde_json::Map<String, serde_json::Value> = self
            .model_defaults
            .as_ref()
            .map(|defaults| defaults.values.clone().into_iter().collect())
            .unwrap_or_default();
        for (field, observed) in self
            .observations
            .values
            .iter()
            .chain(&self.observations.unknown_support_fields)
        {
            effective.insert(field.clone(), observed.value.clone());
        }
        effective.extend(print.clone());
        effective
    }
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum ProfileError {
    #[error("Bambu LAN host is required")]
    MissingHost,
    #[error("invalid Bambu LAN host: expected a bare hostname or IP address")]
    InvalidHost,
    #[error("Bambu LAN serial is required")]
    MissingSerial,
    #[error("Bambu LAN serial is too long (maximum 64 bytes)")]
    SerialTooLong,
    #[error("Bambu LAN serial must be printable ASCII without whitespace")]
    InvalidSerial,
    #[error("Bambu LAN timeout must be greater than zero")]
    InvalidTimeout,
}

pub fn validate_profile(host: &str, serial: &str) -> Result<(), ProfileError> {
    validate_host(host)?;
    validate_serial(serial)
}

pub fn validate_host(host: &str) -> Result<(), ProfileError> {
    if host.is_empty() {
        return Err(ProfileError::MissingHost);
    }
    if host.trim() != host
        || host.chars().any(char::is_whitespace)
        || host.contains("://")
        || host.contains(['/', '@', '[', ']'])
    {
        return Err(ProfileError::InvalidHost);
    }
    if IpAddr::from_str(host).is_ok() {
        return Ok(());
    }
    if host.contains(':') || host.len() > 253 || !valid_hostname(host) {
        return Err(ProfileError::InvalidHost);
    }
    Ok(())
}

fn valid_hostname(host: &str) -> bool {
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

pub fn validate_serial(serial: &str) -> Result<(), ProfileError> {
    if serial.is_empty() {
        return Err(ProfileError::MissingSerial);
    }
    if serial.len() > 64 {
        return Err(ProfileError::SerialTooLong);
    }
    if !serial.bytes().all(|byte| (b'!'..=b'~').contains(&byte)) {
        return Err(ProfileError::InvalidSerial);
    }
    Ok(())
}

/// Formats the fixed Bambu MQTT endpoint, including brackets for IPv6 literals.
pub fn mqtt_endpoint(host: &str) -> String {
    if host
        .parse::<IpAddr>()
        .is_ok_and(|address| address.is_ipv6())
    {
        format!("[{host}]:{MQTT_PORT}")
    } else {
        format!("{host}:{MQTT_PORT}")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MqttTopics {
    pub request: String,
    pub report: String,
}

impl MqttTopics {
    pub fn for_serial(serial: &str) -> Self {
        Self {
            request: format!("device/{serial}/request"),
            report: format!("device/{serial}/report"),
        }
    }
}

/// Builds Bambu's full-status request. The caller owns sequence allocation.
pub fn pushall_payload(sequence_id: u64) -> String {
    serde_json::to_string(&Pushall {
        pushing: Pushing {
            sequence_id: sequence_id.to_string(),
            command: "pushall",
            version: 1,
            push_target: 1,
        },
    })
    .expect("serializing a fixed Bambu pushall payload cannot fail")
}

/// Extracts the sequence ID from a known Bambu command envelope.
///
/// Invalid or unrelated JSON is deliberately ignored, matching the Go driver:
/// it must not be mistaken for a response to the active request.
pub fn payload_sequence_id(payload: &[u8]) -> Option<String> {
    let envelope: Envelope = serde_json::from_slice(payload).ok()?;
    envelope
        .print
        .or(envelope.system)
        .or(envelope.pushing)
        .and_then(|command| command.sequence_id)
}

pub fn is_pushall_payload(payload: &[u8]) -> bool {
    serde_json::from_slice::<Envelope>(payload)
        .ok()
        .and_then(|envelope| envelope.pushing)
        .is_some_and(|pushing| pushing.command.as_deref() == Some("pushall"))
}

const TLS_FINGERPRINT_PREFIX: &str = "sha256:";

/// Returns whether a fingerprint follows Melt's pinned-certificate format.
pub fn is_valid_tls_fingerprint(fingerprint: &str) -> bool {
    fingerprint.len() == TLS_FINGERPRINT_PREFIX.len() + 64
        && fingerprint.starts_with(TLS_FINGERPRINT_PREFIX)
        && fingerprint[TLS_FINGERPRINT_PREFIX.len()..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn tls_fingerprint(certificate_der: &[u8]) -> String {
    let digest: String = Sha256::digest(certificate_der)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{digest}")
}

/// Verifies a presented certificate after a transport completes its handshake.
///
/// Bambu LAN certificates are normally self-signed, so a TLS transport must
/// disable platform CA verification and call this pin check instead.
pub fn verify_tls_fingerprint(
    insecure: bool,
    expected: &str,
    certificate_der: &[u8],
) -> Result<(), TlsPinError> {
    if insecure {
        return Ok(());
    }
    if !is_valid_tls_fingerprint(expected) {
        return Err(TlsPinError::MissingOrInvalid);
    }
    if tls_fingerprint(certificate_der) != expected {
        return Err(TlsPinError::Mismatch);
    }
    Ok(())
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum TlsPinError {
    #[error("TLS fingerprint is missing or invalid")]
    MissingOrInvalid,
    #[error("TLS fingerprint does not match the printer certificate")]
    Mismatch,
}

#[derive(Debug, Error)]
pub enum CameraError {
    #[error("Bambu camera access code is missing")]
    MissingAccessCode,
    #[error("Bambu camera TLS certificate is unavailable")]
    MissingCertificate,
    #[error("Bambu camera TLS fingerprint verification failed")]
    Pin(#[from] TlsPinError),
    #[error("Bambu camera connection failed")]
    Connect(#[source] io::Error),
    #[error("Bambu camera TLS handshake failed")]
    Tls,
    #[error("Bambu camera certificate identity does not match the printer serial")]
    Identity,
    #[error("Bambu camera authentication failed")]
    Authentication(#[source] io::Error),
    #[error("Bambu camera frame is invalid")]
    InvalidFrame,
    #[error("Bambu camera stream failed")]
    Stream(#[source] io::Error),
    #[error("Bambu camera does not provide the requested encoded media")]
    UnsupportedMedia,
    #[error(
        "Bambu camera live view is switched off; enable LAN Only Liveview on the printer screen"
    )]
    LiveViewDisabled,
    #[error(
        "Bambu camera rejected the live-view request; check that LAN Only Liveview is enabled on the printer screen"
    )]
    LiveViewRejected,
}

/// A real Bambu LAN camera stream, converted from whichever protocol the
/// printer actually speaks into the standard MJPEG multipart response used
/// by browser image tags. H/X-series printers only serve their camera over
/// RTSPS/H.264 on port 322; A1/A1 mini serve the classic framed-TLS MJPEG
/// protocol on port 6000. `open_mjpeg_stream` probes for the former first
/// and falls back to the latter, so callers never need to know which one a
/// given printer uses.
pub struct MjpegStream {
    source: MjpegSource,
    pending: Vec<u8>,
}

enum MjpegSource {
    /// The connection and the frame that proved it while it was opened.
    Classic(SslStream<TcpStream>, Option<Vec<u8>>),
    H264(Box<H264Stream>),
}

impl MjpegStream {
    /// Wraps a decoding H.264 stream from any RTSP camera as MJPEG.
    pub(crate) fn from_h264(stream: H264Stream) -> Self {
        Self {
            source: MjpegSource::H264(Box::new(stream)),
            pending: Vec::new(),
        }
    }

    /// Returns a socket handle that can interrupt a blocked stream read.
    pub fn shutdown_handle(&self) -> io::Result<TcpStream> {
        match &self.source {
            MjpegSource::Classic(connection, _) => connection.get_ref().try_clone(),
            MjpegSource::H264(stream) => stream.shutdown_handle(),
        }
    }

    pub fn next_frame(&mut self) -> io::Result<Vec<u8>> {
        match &mut self.source {
            MjpegSource::Classic(connection, first_frame) => match first_frame.take() {
                Some(frame) => Ok(frame),
                None => read_camera_frame(connection),
            },
            MjpegSource::H264(stream) => stream.next_jpeg_frame(),
        }
    }
}

impl Read for MjpegStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.pending.is_empty() {
            let frame = self.next_frame()?;
            self.pending = multipart_frame(&frame);
        }
        let count = buffer.len().min(self.pending.len());
        buffer[..count].copy_from_slice(&self.pending[..count]);
        self.pending.drain(..count);
        Ok(count)
    }
}

/// Connects to the Bambu LAN camera endpoint and returns its live stream.
///
/// No stream is synthesized: a successful return means the printer accepted
/// the camera connection and its authentication. RTSPS (port 322, H.264) is
/// tried first since that's what H/X-series printers exclusively serve; the
/// classic MJPEG protocol (port 6000) is only tried as a fallback, and only
/// when the RTSPS attempt failed for a reason other than a TLS pin or
/// certificate-identity failure (see `open_with_fallback`).
pub fn open_mjpeg_stream(
    profile: &Profile,
    access_code: Option<&str>,
    fingerprint: Option<&str>,
    timeout: Duration,
) -> Result<MjpegStream, CameraError> {
    let access_code = access_code
        .filter(|value| !value.is_empty())
        .ok_or(CameraError::MissingAccessCode)?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| CameraError::Connect(io::Error::from(io::ErrorKind::TimedOut)))?;

    let classic = || {
        open_classic_mjpeg_stream(
            profile,
            Some(access_code),
            fingerprint,
            camera_time_remaining(deadline)?,
        )
    };
    // Discovery gives us a strong ordering hint. Unknown models still probe
    // RTSPS first, but both attempts share one caller-supplied deadline.
    if profile.default_capabilities().camera == CameraTransport::MjpegTls {
        return classic();
    }
    open_with_fallback(
        || {
            rtsp::open_decoded_h264_stream(
                profile,
                access_code,
                fingerprint,
                camera_time_remaining(deadline)?,
            )
            .map(MjpegStream::from_h264)
        },
        classic,
    )
}

/// Opens the preferred camera transport and, if that fails, the other one.
/// The one-shot path and the shared camera owner both fall back through here.
///
/// A TLS pin or certificate-identity failure is a security signal, not
/// evidence that the printer lacks a transport, so it ends the attempt.
/// When both transports fail, `failure_rank` picks the failure to report.
fn open_with_fallback<T>(
    preferred: impl FnOnce() -> Result<T, CameraError>,
    fallback: impl FnOnce() -> Result<T, CameraError>,
) -> Result<T, CameraError> {
    match preferred() {
        Ok(stream) => Ok(stream),
        Err(error @ (CameraError::Pin(_) | CameraError::Identity)) => Err(error),
        Err(first) => fallback().map_err(|second| {
            if failure_rank(&first) > failure_rank(&second) {
                first
            } else {
                second
            }
        }),
    }
}

/// Orders the failures of a two-transport attempt. A TLS pin or
/// certificate-identity failure comes first: no other error may hide it,
/// whichever attempt it came from. The rest are ordered by what they explain.
/// A printer whose port 6000 is the file service rejects the classic
/// handshake whatever the access code is, so that rejection must not hide
/// credentials the RTSPS server refused. The rejection in turn says more than
/// a port that did not answer.
fn failure_rank(error: &CameraError) -> u8 {
    match error {
        CameraError::Pin(_) | CameraError::Identity => 3,
        CameraError::Authentication(_) => 2,
        CameraError::LiveViewRejected => 1,
        _ => 0,
    }
}

/// Opens only the classic framed-TLS MJPEG transport. Camera negotiation uses
/// this after an explicit advertisement or as one arm of a safe probe.
///
/// The printer completes TLS and takes the auth packet even when it refuses
/// live view, so success means one JPEG frame arrived within `timeout`.
pub fn open_classic_mjpeg_stream(
    profile: &Profile,
    access_code: Option<&str>,
    fingerprint: Option<&str>,
    timeout: Duration,
) -> Result<MjpegStream, CameraError> {
    let access_code = access_code
        .filter(|value| !value.is_empty())
        .ok_or(CameraError::MissingAccessCode)?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| CameraError::Connect(io::Error::from(io::ErrorKind::TimedOut)))?;
    let mut connection = open_camera_connection(profile, fingerprint, deadline)?;
    send_camera_auth(&mut connection, access_code).map_err(CameraError::Authentication)?;
    transport::set_socket_idle_timeout(connection.get_ref(), camera_time_remaining(deadline)?)
        .map_err(|_| CameraError::Tls)?;
    // ponytail: the remaining budget bounds each read, not the whole frame; a
    // printer that trickles its first frame can overrun the caller's deadline.
    let first_frame = read_first_camera_frame(&mut connection)?;
    // The first frame used the remaining connect budget, which on the RTSPS
    // fallback path can be a fraction of a second. A live stream needs the
    // profile's steady-state idle budget instead.
    transport::set_socket_idle_timeout(connection.get_ref(), profile.timeout())
        .map_err(|_| CameraError::Tls)?;
    Ok(MjpegStream {
        source: MjpegSource::Classic(connection, Some(first_frame)),
        pending: Vec::new(),
    })
}

fn camera_time_remaining(deadline: Instant) -> Result<Duration, CameraError> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| CameraError::Connect(io::Error::from(io::ErrorKind::TimedOut)))
}

/// Opens the native H.264/RTP camera stream without decoding it.
pub fn open_h264_stream(
    profile: &Profile,
    access_code: Option<&str>,
    fingerprint: Option<&str>,
    timeout: Duration,
) -> Result<H264Stream, CameraError> {
    let access_code = access_code
        .filter(|value| !value.is_empty())
        .ok_or(CameraError::MissingAccessCode)?;
    rtsp::open_h264_stream(profile, access_code, fingerprint, timeout)
}

/// Opens the native H.264 stream with preview decoding enabled while retaining
/// the original RTP access units for zero-transcode WebRTC forwarding.
pub fn open_decoded_h264_stream(
    profile: &Profile,
    access_code: Option<&str>,
    fingerprint: Option<&str>,
    timeout: Duration,
) -> Result<H264Stream, CameraError> {
    let access_code = access_code
        .filter(|value| !value.is_empty())
        .ok_or(CameraError::MissingAccessCode)?;
    rtsp::open_decoded_h264_stream(profile, access_code, fingerprint, timeout)
}

/// Captures one actual JPEG frame from the Bambu LAN camera endpoint.
pub fn snapshot(
    profile: &Profile,
    access_code: Option<&str>,
    fingerprint: Option<&str>,
    timeout: Duration,
) -> Result<Vec<u8>, CameraError> {
    let mut stream = open_mjpeg_stream(profile, access_code, fingerprint, timeout)?;
    stream.next_frame().map_err(|error| match error.kind() {
        io::ErrorKind::InvalidData => CameraError::InvalidFrame,
        _ => CameraError::Stream(error),
    })
}

fn open_camera_connection(
    profile: &Profile,
    fingerprint: Option<&str>,
    deadline: Instant,
) -> Result<SslStream<TcpStream>, CameraError> {
    let connector = transport::tls_connector().map_err(|_| CameraError::Tls)?;
    let (stream, _) = transport::open_tls(
        &connector,
        profile,
        CAMERA_PORT,
        fingerprint,
        true,
        deadline,
    )
    .map_err(|error| match error {
        TransportError::Pin(error) => CameraError::Pin(error),
        TransportError::MissingCertificate => CameraError::MissingCertificate,
        TransportError::CertificateIdentity => CameraError::Identity,
        TransportError::Tls => CameraError::Tls,
        TransportError::Timeout => CameraError::Connect(io::Error::from(io::ErrorKind::TimedOut)),
        _ => CameraError::Connect(io::Error::from(io::ErrorKind::ConnectionRefused)),
    })?;
    Ok(stream)
}

fn send_camera_auth(connection: &mut impl Write, access_code: &str) -> io::Result<()> {
    let mut packet = [0; CAMERA_AUTH_SIZE];
    packet[0] = 0x40;
    packet[5] = 0x30;
    packet[16..48].copy_from_slice(&padded_camera_credential(MQTT_USERNAME));
    packet[48..80].copy_from_slice(&padded_camera_credential(access_code));
    connection.write_all(&packet)
}

fn padded_camera_credential(value: &str) -> [u8; 32] {
    let mut bytes = [0; 32];
    let length = value.len().min(bytes.len());
    bytes[..length].copy_from_slice(&value.as_bytes()[..length]);
    bytes
}

fn read_camera_frame(connection: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0; CAMERA_FRAME_HEADER_SIZE];
    connection.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header[..4].try_into().expect("fixed frame header"));
    if size == 0 || size > CAMERA_MAX_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid camera frame size",
        ));
    }
    let mut frame = vec![0; size as usize];
    connection.read_exact(&mut frame)?;
    if !frame.starts_with(&JPEG_START_OF_IMAGE) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "camera frame is not a JPEG image",
        ));
    }
    Ok(frame)
}

/// Reads the printer's answer to the auth packet. Anything other than a JPEG
/// frame is the printer refusing live view, or a port that is not its camera.
fn read_first_camera_frame(connection: &mut impl Read) -> Result<Vec<u8>, CameraError> {
    read_camera_frame(connection).map_err(|error| match error.kind() {
        io::ErrorKind::InvalidData => CameraError::LiveViewRejected,
        _ => CameraError::Stream(error),
    })
}

fn multipart_frame(frame: &[u8]) -> Vec<u8> {
    let mut part = format!(
        "--{MJPEG_BOUNDARY}\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
        frame.len()
    )
    .into_bytes();
    part.extend_from_slice(frame);
    part.extend_from_slice(b"\r\n");
    part
}

#[derive(Deserialize)]
struct Envelope {
    print: Option<CommandEnvelope>,
    system: Option<CommandEnvelope>,
    pushing: Option<CommandEnvelope>,
}

#[derive(Deserialize)]
struct CommandEnvelope {
    sequence_id: Option<String>,
    command: Option<String>,
}

#[derive(Serialize)]
struct Pushall {
    pushing: Pushing,
}

#[derive(Serialize)]
struct Pushing {
    sequence_id: String,
    command: &'static str,
    version: u8,
    push_target: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_bare_hosts_and_printable_serials() {
        for host in ["192.168.1.5", "printer.local", "printer", "2001:db8::1"] {
            assert!(validate_profile(host, "01S09C450100XXX").is_ok(), "{host}");
        }
    }

    #[test]
    fn rejects_bambu_hosts_that_would_change_the_fixed_endpoint() {
        for host in [
            "",
            "https://printer.local",
            "printer.local:8883",
            "printer.local/api",
            "[::1]",
            "printer local",
            "-printer.local",
        ] {
            assert!(validate_host(host).is_err(), "{host}");
        }
    }

    #[test]
    fn rejects_missing_or_unsafe_serials() {
        assert_eq!(validate_serial(""), Err(ProfileError::MissingSerial));
        assert_eq!(
            validate_serial("serial with whitespace"),
            Err(ProfileError::InvalidSerial)
        );
        assert_eq!(
            validate_serial(&"a".repeat(65)),
            Err(ProfileError::SerialTooLong)
        );
    }

    #[test]
    fn formats_fixed_endpoint_and_topics() {
        let profile = Profile::new("2001:db8::1", "SN001", false).unwrap();
        assert_eq!(profile.mqtt_endpoint(), "[2001:db8::1]:8883");
        assert_eq!(
            profile.mqtt_topics(),
            MqttTopics {
                request: "device/SN001/request".into(),
                report: "device/SN001/report".into(),
            }
        );
    }

    #[test]
    fn classifies_supported_model_families_without_exact_model_matches() {
        for (model, family) in [
            ("A1 mini", ModelFamily::A1),
            ("A2L", ModelFamily::A2),
            ("P1S", ModelFamily::P1),
            ("P2S", ModelFamily::P2),
            ("X1 Carbon", ModelFamily::X1),
            ("X2C", ModelFamily::X2),
            ("H2D", ModelFamily::H2),
            ("future-printer", ModelFamily::Unknown),
        ] {
            assert_eq!(ModelFamily::from_model(model), family, "{model}");
        }
    }

    #[test]
    fn manufacturer_profiles_naming_the_classic_transport_set_the_camera_default() {
        let profiles: serde_json::Value = serde_json::from_str(include_str!(
            "../../../fixtures/bambu/camera/classic-liveview-profiles/profiles.json"
        ))
        .unwrap();
        let profiles = profiles["profiles"].as_array().unwrap();
        assert_eq!(profiles.len(), 5);
        for profile in profiles {
            let model = profile["modelId"].as_str().unwrap();
            assert_eq!(profile["liveviewLocal"]["00.00.00.00"], "local", "{model}");
            assert_eq!(
                RuntimeCapabilities::for_model(model).camera,
                CameraTransport::MjpegTls,
                "{model}"
            );
        }
    }

    #[test]
    fn derives_conservative_transport_hints_from_the_model() {
        let p1p = RuntimeCapabilities::for_model("P1P");
        assert_eq!(p1p.camera, CameraTransport::MjpegTls);
        assert_eq!(p1p.storage_transport, StorageTransport::Ftps);

        let h2d = RuntimeCapabilities::for_model("H2D");
        assert_eq!(h2d.camera, CameraTransport::RtspsH264);
        assert_eq!(h2d.storage_transport, StorageTransport::Tunnel6000);
        assert_eq!(h2d.extruder_count, Some(2));

        assert_eq!(RuntimeCapabilities::for_model("H2C").extruder_count, None);
        assert_eq!(RuntimeCapabilities::for_model("X2D").extruder_count, None);

        let unknown = RuntimeCapabilities::for_model("");
        assert_eq!(unknown.model_family, ModelFamily::Unknown);
        assert_eq!(unknown.camera, CameraTransport::Unknown);
        assert!(unknown.storage_volumes.is_empty());
        assert_eq!(unknown.ams_supported, None);
    }

    #[test]
    fn model_changes_connection_identity() {
        let p1 = Profile::new("printer.local", "SN001", false)
            .unwrap()
            .with_model("P1S");
        let h2 = Profile::new("printer.local", "SN001", false)
            .unwrap()
            .with_model("H2D");

        assert_ne!(
            p1.connection_identity(Some("code"), None),
            h2.connection_identity(Some("code"), None)
        );
    }

    #[test]
    fn builds_and_recognizes_pushall_payloads() {
        let payload = pushall_payload(42);
        assert_eq!(
            payload,
            r#"{"pushing":{"sequence_id":"42","command":"pushall","version":1,"push_target":1}}"#
        );
        assert_eq!(
            payload_sequence_id(payload.as_bytes()).as_deref(),
            Some("42")
        );
        assert!(is_pushall_payload(payload.as_bytes()));
    }

    #[test]
    fn only_extracts_sequence_ids_from_known_string_envelopes() {
        assert_eq!(
            payload_sequence_id(br#"{"system":{"sequence_id":"13","command":"ledctrl"}}"#)
                .as_deref(),
            Some("13")
        );
        assert_eq!(
            payload_sequence_id(br#"{"print":{"sequence_id":13}}"#),
            None
        );
        assert_eq!(payload_sequence_id(b"not json"), None);
    }

    #[test]
    fn validates_and_verifies_tls_pins() {
        let certificate = b"test certificate";
        let fingerprint = tls_fingerprint(certificate);
        assert!(is_valid_tls_fingerprint(&fingerprint));
        assert_eq!(
            verify_tls_fingerprint(false, &fingerprint, certificate),
            Ok(())
        );
        assert_eq!(
            verify_tls_fingerprint(false, &fingerprint, b"other certificate"),
            Err(TlsPinError::Mismatch)
        );
        assert_eq!(
            verify_tls_fingerprint(false, "", certificate),
            Err(TlsPinError::MissingOrInvalid)
        );
        assert_eq!(verify_tls_fingerprint(true, "", certificate), Ok(()));
    }

    #[test]
    fn camera_auth_packet_uses_bambu_wire_layout() {
        let mut packet = Vec::new();
        send_camera_auth(&mut packet, "secret").unwrap();

        assert_eq!(packet.len(), CAMERA_AUTH_SIZE);
        assert_eq!(&packet[..8], &[0x40, 0, 0, 0, 0, 0x30, 0, 0]);
        assert_eq!(&packet[16..20], b"bblp");
        assert_eq!(&packet[48..54], b"secret");
        assert!(packet[54..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn tls_trust_failures_end_the_attempt_and_are_never_hidden() {
        let unreachable = || -> Result<(), CameraError> {
            panic!("a TLS trust failure must not fall back to the other transport")
        };
        assert!(matches!(
            open_with_fallback(|| Err(CameraError::Identity), unreachable),
            Err(CameraError::Identity)
        ));
        assert!(matches!(
            open_with_fallback(|| Err(CameraError::Pin(TlsPinError::Mismatch)), unreachable),
            Err(CameraError::Pin(TlsPinError::Mismatch))
        ));
        // A port that does not answer is still followed by the other transport.
        let refused = || {
            Err(CameraError::Connect(
                io::ErrorKind::ConnectionRefused.into(),
            ))
        };
        assert!(matches!(open_with_fallback(refused, || Ok(())), Ok(())));

        // A trust failure on the fallback attempt outranks whatever failed first.
        let refused_code = || {
            Err::<(), _>(CameraError::Authentication(
                io::ErrorKind::PermissionDenied.into(),
            ))
        };
        assert!(matches!(
            open_with_fallback(refused_code, || Err(CameraError::Pin(
                TlsPinError::Mismatch
            ))),
            Err(CameraError::Pin(TlsPinError::Mismatch))
        ));
        assert!(matches!(
            open_with_fallback(
                || Err::<(), _>(CameraError::LiveViewRejected),
                || Err(CameraError::Identity)
            ),
            Err(CameraError::Identity)
        ));
    }

    #[test]
    fn a_refused_access_code_is_not_reported_as_a_live_view_rejection() {
        let refused_code = || {
            Err::<(), _>(CameraError::Authentication(
                io::ErrorKind::PermissionDenied.into(),
            ))
        };
        let closed_port = || {
            Err::<(), _>(CameraError::Connect(
                io::ErrorKind::ConnectionRefused.into(),
            ))
        };
        let rejected = || Err::<(), _>(CameraError::LiveViewRejected);

        // RTSPS refused the access code, then port 6000 rejected the handshake.
        assert!(matches!(
            open_with_fallback(refused_code, rejected),
            Err(CameraError::Authentication(_))
        ));
        // RTSPS is not listening, as when live view is switched off.
        assert!(matches!(
            open_with_fallback(closed_port, rejected),
            Err(CameraError::LiveViewRejected)
        ));
        // A classic-first printer keeps its rejection when RTSPS is closed.
        assert!(matches!(
            open_with_fallback(rejected, closed_port),
            Err(CameraError::LiveViewRejected)
        ));
    }

    #[test]
    fn the_live_view_rejection_is_not_a_camera_frame() {
        let exchange: serde_json::Value = serde_json::from_str(include_str!(
            "../../../fixtures/bambu/camera/classic-liveview-reject/exchange.json"
        ))
        .unwrap();
        let reply = &exchange["reply"];
        let status = reply["status"].as_str().unwrap().trim_start_matches("0x");
        let payload = reply["payloadHex"].as_str().unwrap();
        let mut wire = Vec::new();
        wire.extend_from_slice(&(reply["payloadLength"].as_u64().unwrap() as u32).to_le_bytes());
        wire.extend_from_slice(&u32::from_str_radix(status, 16).unwrap().to_le_bytes());
        wire.extend_from_slice(&[0; CAMERA_FRAME_HEADER_SIZE - 8]);
        wire.extend(
            (0..payload.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&payload[at..at + 2], 16).unwrap()),
        );

        let err = read_camera_frame(&mut io::Cursor::new(&wire)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(matches!(
            read_first_camera_frame(&mut io::Cursor::new(&wire)),
            Err(CameraError::LiveViewRejected)
        ));
        // A peer that closes without answering is a stream failure instead.
        assert!(matches!(
            read_first_camera_frame(&mut io::empty()),
            Err(CameraError::Stream(_))
        ));
    }

    #[test]
    fn camera_frames_are_bounded_and_reemitted_as_mjpeg() {
        let jpeg = b"\xFF\xD8jpeg";
        let mut wire = Vec::new();
        wire.extend_from_slice(&(jpeg.len() as u32).to_le_bytes());
        wire.extend_from_slice(&[0; CAMERA_FRAME_HEADER_SIZE - 4]);
        wire.extend_from_slice(jpeg);

        let frame = read_camera_frame(&mut io::Cursor::new(wire)).unwrap();
        assert_eq!(frame, jpeg);
        assert_eq!(
            multipart_frame(&frame),
            b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: 6\r\n\r\n\xFF\xD8jpeg\r\n"
        );

        let err =
            read_camera_frame(&mut io::Cursor::new([0; CAMERA_FRAME_HEADER_SIZE])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
