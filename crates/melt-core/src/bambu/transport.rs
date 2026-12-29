use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs::{self, File},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, TryLockError, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use crate::firmware_updates::{FirmwareUpdateIssue, FirmwareUpdateReport};
use crate::moonraker::{
    ActiveFilament, Airduct, AmsData, AmsDrying, AmsTray, AmsUnit, BambuExtension,
    ControlInventory, DryingRequest, DryingResult, DryingSetting, DryingStatus, Extensions,
    FanControl, FanKind, FanMode, FanResult, FileEntry, FileEntryType, FileList, FileRoot,
    GcodePosition, Hotend, HotendRack, Job, JobResult, LightControl, LightKind, LightMode,
    LightResult, LightState, MotionResult, MotionState, PrintMeta, PrinterState, Progress,
    SpeedResult, Status, StatusError, StatusWarning, Temperature, TemperatureControl,
    TemperatureKind, TemperatureResult, TemperatureTargets, Temperatures, TimeEstimates, Timelapse,
    ToolPosition, Wifi,
};
use crate::trace::TraceEvent;
use openssl::ssl::{
    SslConnector, SslMethod, SslSession, SslSessionRef, SslStream, SslVerifyMode, SslVersion,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use thiserror::Error;
use time::{Date, Month, OffsetDateTime, Time, format_description::well_known::Rfc3339};

use super::{AmsSlot, package::MAX_PROJECT_FILAMENTS};
use super::{
    AuthorizationMode, BedLevelingSupport, CanonicalModel, FirmwareInventory, MQTT_USERNAME,
    MappingStatus, MqttTopics, PrintStage, PrintStageEvent, Profile, RuntimeCapabilities,
    StorageTransport, StorageVolume, TlsPinError, fetch_public_firmware, firmware::update_report,
    is_pushall_payload, is_valid_tls_fingerprint, merge_public_catalogue_report,
    preflight_print_package, pushall_payload, resolve_authorization, tls_fingerprint, tunnel,
    verify_tls_fingerprint,
};

#[cfg(test)]
use super::payload_sequence_id;

const FTP_PORT: u16 = 990;
const FILE_ROOT: &str = "sdcard";
const MAX_MQTT_PACKET_SIZE: usize = 8 << 20;
const MAX_FTP_REPLY_SIZE: usize = 64 << 10;
const MAX_FTP_LISTING_SIZE: u64 = 8 << 20;
const FTP_LISTING_CLOCK_SKEW: time::Duration = time::Duration::DAY;
// ponytail: fixed wait. A refusing FTP service greets at once; only a port
// that speaks TLS after all stays silent for the whole of it.
const FTP_CLEARTEXT_PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// An upload's stall and completion waits last at least this many command
/// timeouts (a minute by default): storage pauses mid-file for longer than a
/// command takes, and the final reply can trail the last byte by 30 s.
const FTP_TRANSFER_TIMEOUT_FACTOR: u32 = 6;
const MAX_LIST_DEPTH: u8 = 32;
const MAX_LIST_ENTRIES: usize = 50_000;
const PUSHALL_INTERVAL: Duration = Duration::from_secs(3);
const PUSHING_START_INTERVAL: Duration = Duration::from_secs(15);
const MQTT_DRAIN_QUIET_WINDOW: Duration = Duration::from_millis(5);
const STATUS_STREAM_SILENCE: Duration = Duration::from_secs(15);
const STATUS_STREAM_START_AFTER: Duration = Duration::from_secs(20);
const STATUS_STREAM_OFFLINE_AFTER: Duration = Duration::from_secs(30);
const STATUS_FULL_REFRESH_INTERVAL: Duration = Duration::from_secs(5 * 60);
const STATUS_DECODE_ERROR_BUDGET: u8 = 5;
const VERSION_RETRY_INTERVAL: Duration = Duration::from_secs(2);
const VERSION_MAX_ATTEMPTS: u8 = 10;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
static STORAGE_GATES: OnceLock<Mutex<HashMap<String, Weak<Mutex<()>>>>> = OnceLock::new();
#[derive(Debug, Error)]
pub enum Error {
    #[error("Bambu access code is required")]
    MissingAccessCode,
    #[error("invalid Bambu access code")]
    InvalidAccessCode,
    #[error("{0}")]
    Pin(#[from] TlsPinError),
    #[error("Bambu TLS certificate is unavailable")]
    MissingCertificate,
    #[error("Bambu TLS certificate identity does not match the configured printer serial")]
    CertificateIdentity,
    #[error("Bambu connection failed")]
    Connection,
    #[error("Bambu TLS handshake failed")]
    Tls,
    #[error("Bambu MQTT authentication rejected")]
    Authentication,
    #[error("Bambu printer operation timed out")]
    Timeout,
    #[error("Print start could not be confirmed. Check the printer before trying again.")]
    StartUnconfirmed,
    #[error("The printer stopped preparing the job before printing began.")]
    StartAborted,
    #[error("The destination storage is read-only.")]
    ReadOnlyStorage,
    #[error("The destination has insufficient free space for this file.")]
    InsufficientStorage,
    #[error("invalid response from Bambu printer")]
    InvalidResponse,
    #[error("Bambu printer rejected the command")]
    CommandRejected,
    #[error("Bambu printer rejected an unsigned command")]
    UnsignedCommand,
    #[error(
        "Bambu printer requires signed commands for {0:?}; Melt does not support signed mutations, so enable Developer Mode/LAN-only mode"
    )]
    AuthorizationRequired(MutationClass),
    #[error(
        "conflicting Bambu authorization evidence blocks {0:?}; refresh printer status and inspect compatibility diagnostics"
    )]
    AuthorizationConflict(MutationClass),
    #[error("invalid Bambu device path")]
    InvalidDevicePath,
    #[error("Bambu file already exists")]
    FileAlreadyExists,
    #[error("Bambu destination is a directory")]
    DirectoryDestination,
    #[error("Bambu file transfer failed")]
    FileTransfer,
    #[error(
        "Bambu printer file service is busy or out of connections; retry later, or restart the printer if it keeps refusing"
    )]
    FileServiceBusy,
    #[error("Bambu does not support {0}")]
    Unsupported(&'static str),
    #[error("invalid Bambu temperature target")]
    InvalidTemperatureTarget,
    #[error("invalid Bambu motion request")]
    InvalidMotion,
    #[error("invalid Bambu speed profile")]
    InvalidSpeedProfile,
    #[error("local file operation failed")]
    LocalIo,
    #[error("print package preflight failed")]
    PreflightRejected,
    #[error("invalid AMS drying request: {0}")]
    InvalidDryingRequest(&'static str),
    #[error("AMS drying is blocked: {0}")]
    DryingBlocked(&'static str),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MutationClass {
    FileWrite,
    PrintStart,
    PrintControl,
    EmergencyStop,
    Motion,
    Thermal,
    Fan,
    Light,
    Speed,
    Drying,
}

/// Toolhead, air-duct, and hotend-rack commands from Bambu Studio's device
/// panel. Extruder 0 is right, 1 is left.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum DeviceAction {
    SelectExtruder { extruder: u8 },
    Extrude { extruder: u8, millimeters: i8 },
    Airduct { mode: i64, submode: i64 },
    RackHome,
    RackRowA,
    RackRowB,
    RackRead,
}

/// Bambu Studio refuses to move filament below this nozzle temperature.
const EXTRUSION_MINIMUM_CELSIUS: f64 = 170.0;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JobStartOptions {
    pub plate: Option<u32>,
    pub display_name: Option<String>,
    pub skip_leveling: bool,
    pub bed_type: Option<String>,
    pub flow_calibration: bool,
    pub vibration_calibration: bool,
    pub layer_inspection: bool,
    pub timelapse: bool,
    pub use_ams: bool,
    pub ams_mapping: Vec<i32>,
    pub ams_mapping2: Vec<AmsSlot>,
    pub nozzle_mapping: Vec<i32>,
    pub nozzle_offset_calibration: bool,
}

/// Authenticated Bambu LAN operations for one validated profile.
pub struct Client {
    profile: Profile,
    mqtt: Mutex<Option<CachedConnection>>,
    capabilities: Mutex<Option<RuntimeCapabilities>>,
    observed_storage: Mutex<Option<StorageTransport>>,
    storage_gate: Arc<Mutex<()>>,
}

impl Client {
    pub fn new(profile: Profile) -> Self {
        let storage_gate = storage_gate(&profile);
        Self {
            profile,
            mqtt: Mutex::new(None),
            capabilities: Mutex::new(None),
            observed_storage: Mutex::new(None),
            storage_gate,
        }
    }

    /// Performs a TLS and MQTT authentication exchange before a profile is saved.
    ///
    /// A secure profile receives a leaf-certificate fingerprint for TOFU pinning.
    /// An insecure profile stores no pin, but its credentials are still checked
    /// against the printer: insecure means unpinned, not unverified.
    pub fn verify(&self, access_code: Option<&str>) -> Result<Option<String>, Error> {
        let access_code = valid_access_code(access_code)?;
        let deadline = deadline_after(self.profile.timeout())?;
        let connector = tls_connector()?;
        let (stream, fingerprint) = open_tls(
            &connector,
            &self.profile,
            super::MQTT_PORT,
            None,
            false,
            deadline,
        )?;
        let mut mqtt = MqttConnection::new(stream, self.profile.mqtt_topics(), deadline);
        let result = mqtt.connect(access_code);
        mqtt.disconnect();
        result?;
        Ok((!self.profile.insecure()).then_some(fingerprint))
    }

    /// Captures the printer's leaf certificate without authenticating or sending
    /// a printer command. Callers must show and confirm the new pin before use.
    pub fn capture_fingerprint(&self) -> Result<String, Error> {
        let deadline = deadline_after(self.profile.timeout())?;
        let connector = tls_connector()?;
        let (_, fingerprint) = open_tls(
            &connector,
            &self.profile,
            super::MQTT_PORT,
            None,
            false,
            deadline,
        )?;
        Ok(fingerprint)
    }

    pub fn status(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<Status, Error> {
        let payload = pushall_payload(next_sequence());
        let report = self.exchange(access_code, fingerprint, payload, is_full_report)?;
        self.observe_runtime_status(&report);
        let mut status = self.parse_status(&report)?;
        // `observe_runtime_status` has just re-run detection, so the cached
        // identity is the freshest one a status exchange can produce.
        if let Some(model) = self.detected_model_name() {
            status
                .extensions
                .bambu_lan
                .get_or_insert_with(BambuExtension::default)
                .detected_model = Some(model);
        }
        Ok(status)
    }

    fn detected_model_name(&self) -> Option<String> {
        let cached = self.capabilities.lock().ok()?;
        let name = cached.as_ref()?.identity.display_name();
        (!name.is_empty()).then(|| name.to_owned())
    }

    /// The best model this client knows, not merely the one the profile was
    /// typed with. A profile often carries no model at all, and any exchange
    /// that has already run has cached the printer's own report.
    fn detected_model(&self) -> super::CanonicalModel {
        if let Ok(cached) = self.capabilities.lock()
            && let Some(capabilities) = cached.as_ref()
            && capabilities.identity.canonical != super::CanonicalModel::Unknown
        {
            return capabilities.identity.canonical;
        }
        super::detect(
            self.profile.serial(),
            self.profile.model(),
            &Default::default(),
        )
        .identity
        .canonical
    }

    /// Queries firmware module information on the persistent MQTT session and
    /// refines conservative model defaults with facts observed from firmware.
    pub fn runtime_capabilities(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<RuntimeCapabilities, Error> {
        let defaults = self.profile.default_capabilities();
        let serial = self.profile.serial();
        let configured_model = self.profile.model();
        let capabilities = self.with_mqtt(access_code, fingerprint, |mqtt| {
            if mqtt.status_document.is_none() {
                mqtt.exchange(pushall_payload(next_sequence()), is_full_report)?;
            }
            let version = mqtt.query_version()?;
            Ok(refine_runtime_capabilities(
                defaults,
                serial,
                configured_model,
                mqtt.status_document.as_ref(),
                Some(&version),
            ))
        })?;
        *self.capabilities.lock().map_err(|_| Error::Connection)? = Some(capabilities.clone());
        Ok(capabilities)
    }

    /// Reads firmware-update availability without starting or confirming an
    /// update. Bambu supplies targets in the normal status snapshot; installed
    /// module versions come from the existing read-only `info.get_version`
    /// query on the same authenticated MQTT session.
    pub fn firmware_update_status(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        refresh: bool,
    ) -> Result<FirmwareUpdateReport, Error> {
        self.firmware_update_status_with_history(access_code, fingerprint, refresh, false)
    }

    /// Reads LAN update availability and, when requested, the printer's
    /// read-only device catalogue. The history command is deliberately kept
    /// separate from `exchange`: it never sends a pushall refresh or any
    /// update command.
    pub fn firmware_update_status_with_history(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        refresh: bool,
        include_history: bool,
    ) -> Result<FirmwareUpdateReport, Error> {
        self.firmware_update_status_with_sources(
            access_code,
            fingerprint,
            refresh,
            include_history,
            false,
        )
    }

    pub fn firmware_update_status_with_sources(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        refresh: bool,
        include_history: bool,
        include_public_catalogue: bool,
    ) -> Result<FirmwareUpdateReport, Error> {
        let report = self.firmware_update_status_with_history_inner(
            access_code,
            fingerprint,
            refresh,
            include_history,
        )?;
        if !include_public_catalogue {
            return Ok(report);
        }
        let model = self.detected_model();
        match fetch_public_firmware(model, self.profile.timeout()) {
            Ok(release) => Ok(merge_public_catalogue_report(report, &release.version)),
            Err(super::PublicCatalogueError::UnsupportedModel) => {
                let mut issues = report.issues.clone();
                issues.push(FirmwareUpdateIssue {
                    code: "publicCatalogueUnsupportedModel",
                    message: "The configured printer model is not mapped to an official public firmware catalogue.",
                });
                Ok(FirmwareUpdateReport::from_components(
                    report.source,
                    report.components,
                    issues,
                ))
            }
            Err(_) => {
                let mut issues = report.issues.clone();
                issues.push(FirmwareUpdateIssue {
                    code: "publicCatalogueUnavailable",
                    message: "The public firmware catalogue could not be queried.",
                });
                Ok(FirmwareUpdateReport::from_components(
                    report.source,
                    report.components,
                    issues,
                ))
            }
        }
    }

    fn firmware_update_status_with_history_inner(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        refresh: bool,
        include_history: bool,
    ) -> Result<FirmwareUpdateReport, Error> {
        self.with_mqtt(access_code, fingerprint, |mqtt| {
            if refresh || mqtt.status_document.is_none() {
                mqtt.exchange(pushall_payload(next_sequence()), is_full_report)?;
            }
            let version = mqtt.query_version()?;
            let inventory = FirmwareInventory::from_version_info(&version);
            let status = mqtt
                .status_document
                .as_ref()
                .ok_or(Error::InvalidResponse)?;
            let report = update_report(status, &inventory);
            if !include_history {
                return Ok(report);
            }
            match mqtt.query_history() {
                Ok(history) => Ok(super::firmware::merge_history_report(report, &history)),
                Err(_) => {
                    let mut issues = report.issues.clone();
                    issues.push(FirmwareUpdateIssue {
                        code: "historyUnavailable",
                        message: "The printer's read-only firmware catalogue could not be queried.",
                    });
                    Ok(FirmwareUpdateReport::from_components(
                        report.source,
                        report.components,
                        issues,
                    ))
                }
            }
        })
    }

    fn effective_capabilities(&self) -> RuntimeCapabilities {
        self.capabilities
            .lock()
            .ok()
            .and_then(|capabilities| capabilities.clone())
            .unwrap_or_else(|| self.profile.default_capabilities())
    }

    fn parse_status(&self, report: &[u8]) -> Result<Status, Error> {
        let value = serde_json::from_slice(report).map_err(|_| Error::InvalidResponse)?;
        self.parse_status_value(&value)
    }

    fn parse_status_value(&self, report: &Value) -> Result<Status, Error> {
        parse_status_value_with_capabilities(report, &self.effective_capabilities())
    }

    /// Resolves authorization before mutating. A cold client has no cached
    /// capabilities, so without this refresh the documented `signingRequired`
    /// block would silently fall through as `Unknown` on every one-shot client
    /// the CLI builds, and on the first mutation of a pooled one.
    ///
    /// `EmergencyStop` deliberately opts out: it runs on a fresh session
    /// precisely so it never waits on the reusable-session lock, and blocking a
    /// stop behind a status exchange is worse than the gate it would enforce.
    fn authorize_mutation(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        class: MutationClass,
    ) -> Result<(), Error> {
        if class != MutationClass::EmergencyStop && self.cached_authorization().is_none() {
            // Every other class ends in an MQTT command, so a failed resolve
            // only surfaces the same transport error a step earlier. File
            // writes travel over FTPS/:6000 and needed no MQTT at all before
            // this gate existed, so an unreachable broker must not become a
            // new failure mode there. The printer's own rejection of an
            // unsigned write remains the backstop.
            match self.status(access_code, fingerprint) {
                Err(error) if class != MutationClass::FileWrite => return Err(error),
                _ => {}
            }
        }
        match self
            .cached_authorization()
            .unwrap_or(AuthorizationMode::Unknown)
        {
            AuthorizationMode::SigningRequired => Err(Error::AuthorizationRequired(class)),
            AuthorizationMode::ConflictingEvidence => Err(Error::AuthorizationConflict(class)),
            AuthorizationMode::Unknown | AuthorizationMode::DeveloperMode => Ok(()),
        }
    }

    fn cached_authorization(&self) -> Option<AuthorizationMode> {
        self.capabilities
            .lock()
            .ok()
            .and_then(|capabilities| capabilities.clone())
            .map(|capabilities| capabilities.authorization)
    }

    fn observe_runtime_status(&self, report: &[u8]) {
        let Ok(status) = serde_json::from_slice::<Value>(report) else {
            return;
        };
        if let Ok(mut cached) = self.capabilities.lock() {
            let baseline = cached
                .clone()
                .unwrap_or_else(|| self.profile.default_capabilities());
            *cached = Some(refine_runtime_capabilities(
                baseline,
                self.profile.serial(),
                self.profile.model(),
                Some(&status),
                None,
            ));
        }
    }

    fn storage_transport(&self) -> StorageTransport {
        self.observed_storage
            .lock()
            .ok()
            .and_then(|transport| *transport)
            .unwrap_or_else(|| self.effective_capabilities().storage_transport)
    }

    fn remember_storage_transport(&self, transport: StorageTransport) {
        if let Ok(mut observed) = self.observed_storage.lock() {
            *observed = Some(transport);
        }
        // Only refine an existing observation. Creating one here would make
        // `cached_authorization` report a resolved-but-unobserved Unknown and
        // silently disable the mutation gate.
        if let Ok(mut capabilities) = self.capabilities.lock()
            && let Some(capabilities) = capabilities.as_mut()
        {
            capabilities.storage_transport = transport;
        }
    }

    fn ensure_storage_transport(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<StorageTransport, Error> {
        if let Some(transport) = self.observed_storage.lock().ok().and_then(|value| *value) {
            return Ok(transport);
        }
        let preferred = self.storage_transport();
        match self.probe_storage_transport(preferred, access_code, fingerprint) {
            Ok(()) => {
                self.remember_storage_transport(preferred);
                Ok(preferred)
            }
            Err(error) if storage_fallback_allowed(&error) => {
                let fallback = match preferred {
                    StorageTransport::Tunnel6000 => StorageTransport::Ftps,
                    StorageTransport::Ftps => StorageTransport::Tunnel6000,
                    StorageTransport::Unknown => StorageTransport::Ftps,
                };
                self.probe_storage_transport(fallback, access_code, fingerprint)?;
                self.remember_storage_transport(fallback);
                Ok(fallback)
            }
            Err(error) => Err(error),
        }
    }

    fn probe_storage_transport(
        &self,
        transport: StorageTransport,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<(), Error> {
        match transport {
            StorageTransport::Tunnel6000 => {
                tunnel::Connection::open(&self.profile, access_code, fingerprint)?
                    .roots()
                    .map(drop)
            }
            StorageTransport::Ftps => {
                let mut connection = FtpsConnection::open(&self.profile, access_code, fingerprint)?;
                let result = connection.storage_roots().map(drop);
                connection.quit();
                result
            }
            StorageTransport::Unknown => Err(Error::Unsupported("printer storage transport")),
        }
    }

    /// Like [`status`](Self::status), but reuses a live MQTT session across
    /// calls (kept in `cached`) instead of connecting fresh each time.
    ///
    /// A `cached` connection that fails is dropped and retried once with a
    /// fresh connect, so a printer that closes an idle session self-heals on
    /// its next poll.
    pub fn poll_status(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        timeout: Duration,
    ) -> Result<Status, Error> {
        let started = Instant::now();
        let deadline = deadline_after(timeout)?;
        let access_code = valid_access_code(access_code)?;
        validate_pin(&self.profile, fingerprint)?;
        let identity = self
            .profile
            .connection_identity(Some(access_code), fingerprint);
        let payload = pushall_payload(next_sequence());
        let label = format!("poll {}", self.profile.mqtt_topics().request);
        self.trace(TraceEvent::request("mqtt", label.as_str()).with_bytes(payload.len() as u64));
        let result = self.poll_status_inner(access_code, fingerprint, deadline, identity, payload);
        let result = result.and_then(|report| {
            let bytes = report.len() as u64;
            self.observe_runtime_status(&report);
            self.parse_status(&report).map(|status| (status, bytes))
        });
        match &result {
            Ok((_, bytes)) => self.trace(
                TraceEvent::response("mqtt", label)
                    .with_outcome("ok")
                    .with_elapsed_ms(started.elapsed().as_millis() as u64)
                    .with_bytes(*bytes),
            ),
            Err(error) => self.trace(
                TraceEvent::response("mqtt", label)
                    .with_outcome(error.to_string())
                    .with_elapsed_ms(started.elapsed().as_millis() as u64),
            ),
        }
        result.map(|(status, _)| status)
    }

    /// Services an already-authenticated status stream without initiating a
    /// new connection. Intended for the pool's per-printer background worker.
    pub(crate) fn service_cached_status(&self, timeout: Duration) -> bool {
        let Ok(mut cached) = self.mqtt.try_lock() else {
            return true;
        };
        let Some(connection) = cached.as_mut() else {
            return false;
        };
        let Ok(deadline) = deadline_after(timeout) else {
            return true;
        };
        connection.mqtt.deadline = deadline;
        match connection
            .mqtt
            .poll_stream_status(pushall_payload(next_sequence()))
        {
            Ok(_) => true,
            Err(_) => {
                *cached = None;
                false
            }
        }
    }

    fn poll_status_inner(
        &self,
        access_code: &str,
        fingerprint: Option<&str>,
        deadline: Instant,
        identity: [u8; 32],
        payload: String,
    ) -> Result<Vec<u8>, Error> {
        let mut cached = self.lock_mqtt_until(deadline)?;

        if let Some(mqtt) = matching_cached_connection(&mut cached, identity) {
            mqtt.deadline = deadline;
            match mqtt.poll_stream_status(payload.clone()) {
                Ok(StreamPoll::Fresh(report)) => return Ok(report),
                Ok(StreamPoll::Recovering) => return Err(Error::Timeout),
                Err(_) => *cached = None,
            }
        }

        remaining(deadline)?;
        let connector = tls_connector()?;
        let (stream, _) = open_tls(
            &connector,
            &self.profile,
            super::MQTT_PORT,
            fingerprint,
            true,
            deadline,
        )?;
        let mut mqtt = MqttConnection::new(stream, self.profile.mqtt_topics(), deadline);
        mqtt.connect(access_code).and_then(|_| mqtt.subscribe())?;
        let report = mqtt.exchange(payload, is_full_report)?;
        let report = mqtt.status_snapshot().unwrap_or(report);
        *cached = Some(CachedConnection { identity, mqtt });
        Ok(report)
    }

    pub fn job_start(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        device_path: &str,
        mut options: JobStartOptions,
    ) -> Result<JobResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::PrintStart)?;
        let transport = self.ensure_storage_transport(access_code, fingerprint)?;
        let (mut storage, path) = storage_location(transport, device_path)?;
        if path == "/" {
            return Err(Error::InvalidDevicePath);
        }
        validate_job_options(&self.profile, &options)?;
        address_spool_holder(&self.profile, &mut options);
        if self.storage_transport() != super::StorageTransport::Tunnel6000 {
            let mut ftp = FtpsConnection::open(&self.profile, access_code, fingerprint)?;
            storage = ftp.resolve_mount(storage)?.0;
            ftp.quit();
        }
        let tunnel_storage = self.storage_transport() == super::StorageTransport::Tunnel6000;
        let payload = job_start_payload(storage, &path, tunnel_storage, options)?;
        let report = self.exchange(access_code, fingerprint, payload, print_started)?;
        Ok(JobResult {
            state: self.parse_status(&report)?.state,
        })
    }

    /// Preflights, uploads, verifies, and starts one local sliced 3MF package.
    #[allow(clippy::too_many_arguments)]
    pub fn print_file(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        source: &Path,
        destination_root: &str,
        mut options: JobStartOptions,
        inventory: Option<&AmsData>,
        overwrite: bool,
        mut on_stage: impl FnMut(PrintStageEvent),
    ) -> Result<JobResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::PrintStart)?;
        on_stage(stage_event(PrintStage::Inspect, Some(0), None, None));
        let preflight = preflight_print_package(
            source,
            options.display_name.as_deref(),
            options.plate,
            inventory,
        )
        .map_err(|_| Error::PreflightRejected)?;
        if !preflight.ready {
            return Err(Error::PreflightRejected);
        }
        on_stage(stage_event(
            PrintStage::ResolveCapabilities,
            Some(10),
            None,
            Some(format!("{:?}", self.storage_transport())),
        ));
        options.plate = Some(preflight.selected_plate.index);
        options.display_name = Some(preflight.names.display_name.clone());
        if options.ams_mapping.is_empty()
            && let Some(mapping) = &preflight.filament_mapping
            && mapping.status == MappingStatus::Exact
            && !mapping.ams_mapping.is_empty()
        {
            options.use_ams = mapping.use_ams;
            options.ams_mapping.clone_from(&mapping.ams_mapping);
            options.ams_mapping2.clone_from(&mapping.ams_mapping2);
            if options.nozzle_mapping.is_empty() {
                options.nozzle_mapping.clone_from(&mapping.nozzle_mapping);
            }
        }
        on_stage(stage_event(
            PrintStage::ReconcileMaterials,
            Some(20),
            None,
            preflight
                .filament_mapping
                .as_ref()
                .map(|mapping| format!("{:?}", mapping.status)),
        ));
        let destination = destination_path(destination_root, &preflight.names.remote_filename)?;
        on_stage(stage_event(
            PrintStage::ResolveDestination,
            Some(25),
            None,
            Some(destination.clone()),
        ));
        on_stage(stage_event(PrintStage::CheckStorage, Some(30), None, None));
        on_stage(stage_event(PrintStage::Upload, Some(35), Some(0), None));
        let uploaded =
            self.upload_file(access_code, fingerprint, source, &destination, overwrite)?;
        on_stage(stage_event(
            PrintStage::Verify,
            Some(75),
            Some(uploaded),
            None,
        ));
        if uploaded != preflight.package.size_bytes {
            return Err(Error::FileTransfer);
        }
        on_stage(stage_event(
            PrintStage::SendCommand,
            Some(80),
            Some(uploaded),
            None,
        ));
        on_stage(stage_event(
            PrintStage::AwaitAcceptance,
            Some(85),
            Some(uploaded),
            None,
        ));
        on_stage(stage_event(
            PrintStage::AwaitPrintStart,
            Some(95),
            Some(uploaded),
            None,
        ));
        let result = self.job_start(access_code, fingerprint, &destination, options)?;
        on_stage(stage_event(
            PrintStage::Finished,
            Some(100),
            Some(uploaded),
            None,
        ));
        Ok(result)
    }

    /// Skip one sliced object's identify_id. An ACK alone cannot confirm the
    /// change: firmware publishes the effective list in print.s_obj.
    pub fn job_skip_object(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        id: u32,
    ) -> Result<JobResult, Error> {
        let report = self.exchange(
            access_code,
            fingerprint,
            pushall_payload(next_sequence()),
            is_full_report,
        )?;
        self.observe_runtime_status(&report);
        self.authorize_mutation(access_code, fingerprint, MutationClass::PrintControl)?;
        let current: Value = serde_json::from_slice(&report).map_err(|_| Error::InvalidResponse)?;
        if !matches!(
            reported_job_state(&current),
            Some("RUNNING" | "PRINTING" | "PAUSE" | "PAUSED")
        ) {
            return Err(Error::Unsupported(
                "skipping objects outside an active print",
            ));
        }
        let state = self.parse_status_value(&current)?.state;
        if !object_skipped(&current, id) {
            let payload = json!({"print": {
                "command": "skip_objects",
                "sequence_id": next_sequence_id(),
                "obj_list": [id]
            }})
            .to_string();
            self.exchange(access_code, fingerprint, payload, |report| {
                object_skipped(report, id)
            })?;
        }
        Ok(JobResult { state })
    }

    pub fn job_pause(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<JobResult, Error> {
        self.job_control(access_code, fingerprint, "pause", &[PrinterState::Paused])
    }

    pub fn job_resume(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<JobResult, Error> {
        self.job_control(
            access_code,
            fingerprint,
            "resume",
            &[PrinterState::Printing],
        )
    }

    pub fn job_cancel(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<JobResult, Error> {
        // A stopped job rests in `FAILED`, which reads as `Idle` unless the
        // printer reports an error for it: a stop during bed levelling can
        // leave one. Either way the job has ended.
        self.job_control(
            access_code,
            fingerprint,
            "stop",
            &[PrinterState::Idle, PrinterState::Error],
        )
    }

    /// Stops the printer and waits for the report that proves it was accepted.
    ///
    /// M112 travels as a gcode_line, which current firmware refuses when it is
    /// unsigned; a refused stop must never be reported as a successful one.
    pub fn emergency_stop(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<(), Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::EmergencyStop)?;
        self.exchange_fresh(
            access_code,
            fingerprint,
            gcode_payload("M112"),
            is_full_report,
        )
        .map(|_| ())
    }

    pub fn temperature_set(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        targets: TemperatureTargets,
    ) -> Result<TemperatureResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Thermal)?;
        validate_temperature_targets(&targets)?;
        if targets.nozzle_celsius.is_none()
            && targets.bed_celsius.is_none()
            && targets.chamber_celsius.is_none()
        {
            return Err(Error::InvalidTemperatureTarget);
        }

        let nozzle = targets.nozzle_celsius.map(f64::round);
        let bed = targets.bed_celsius.map(f64::round);
        let chamber = targets.chamber_celsius.map(f64::round);
        let status = self.status(access_code, fingerprint)?;
        if let Some(target) = nozzle {
            validate_temperature_control(&status, "nozzle", target)?;
        }
        if let Some(target) = bed {
            validate_temperature_control(&status, "bed", target)?;
        }
        if let Some(target) = chamber {
            validate_temperature_control(&status, "chamber", target)?;
        }
        let mut lines = Vec::new();
        if let Some(value) = nozzle {
            lines.push(format!("M104 S{value:.0}"));
        }
        if let Some(value) = bed {
            lines.push(format!("M140 S{value:.0}"));
        }
        if let Some(value) = chamber {
            lines.push(format!("M141 S{value:.0}"));
        }
        let report = self.exchange(
            access_code,
            fingerprint,
            gcode_payload(&lines.join("\n")),
            |report| {
                let Ok(status) = self.parse_status_value(report) else {
                    return false;
                };
                target_matches(
                    status
                        .temperatures
                        .as_ref()
                        .and_then(|value| value.nozzle.as_ref()),
                    nozzle,
                ) && target_matches(
                    status
                        .temperatures
                        .as_ref()
                        .and_then(|value| value.bed.as_ref()),
                    bed,
                )
            },
        )?;
        let status = self.parse_status(&report)?;
        Ok(TemperatureResult {
            targets: TemperatureTargets {
                nozzle_celsius: nozzle.filter(|_| {
                    status
                        .temperatures
                        .as_ref()
                        .and_then(|value| value.nozzle.as_ref())
                        .and_then(|value| value.target_celsius)
                        .is_some()
                }),
                bed_celsius: bed.filter(|_| {
                    status
                        .temperatures
                        .as_ref()
                        .and_then(|value| value.bed.as_ref())
                        .and_then(|value| value.target_celsius)
                        .is_some()
                }),
                // Bambu does not report a portable chamber target in pushall.
                chamber_celsius: chamber,
            },
        })
    }

    pub fn temperature_set_item(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        item: &str,
        target_celsius: f64,
    ) -> Result<TemperatureResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Thermal)?;
        let target = target_celsius.round();
        let status = self.status(access_code, fingerprint)?;
        validate_temperature_control(&status, item, target)?;

        let payload = if let Some(extruder_index) = nozzle_index(item) {
            set_nozzle_temperature_payload(extruder_index, target)
        } else {
            let command = match item {
                "nozzle" => format!("M104 S{target:.0}"),
                "bed" => format!("M140 S{target:.0}"),
                "chamber" => format!("M141 S{target:.0}"),
                _ => {
                    return Err(Error::Unsupported(
                        "requested temperature on this printer model",
                    ));
                }
            };
            gcode_payload(&command)
        };
        let report = self.exchange(access_code, fingerprint, payload, |report| {
            self.parse_status_value(report)
                .ok()
                .and_then(|status| status.controls.temperatures.get(item).cloned())
                .and_then(|control| control.target_celsius)
                .is_some_and(|reported| (reported - target).abs() < 0.5)
        })?;
        let status = self.parse_status(&report)?;
        let kind = status
            .controls
            .temperatures
            .get(item)
            .map(|control| control.kind)
            .ok_or(Error::InvalidResponse)?;
        Ok(TemperatureResult {
            targets: TemperatureTargets {
                nozzle_celsius: (kind == TemperatureKind::Nozzle).then_some(target),
                bed_celsius: (kind == TemperatureKind::Bed).then_some(target),
                chamber_celsius: (kind == TemperatureKind::Chamber).then_some(target),
            },
        })
    }

    /// Runs the full homing sequence whatever subset is requested. Bambu
    /// Studio never homes Y or Z alone, and Bambuddy reports a lone `G28 Z`
    /// driving the bed into an unparked toolhead on H2 and X1 printers.
    pub fn motion_home(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        _axes: &[crate::moonraker::Axis],
    ) -> Result<MotionResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Motion)?;
        self.command_accepted(access_code, fingerprint, gcode_payload("G28"))
    }

    pub fn motion_jog(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        delta: crate::moonraker::JogDelta,
    ) -> Result<MotionResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Motion)?;
        validate_jog(delta)?;
        let mut movement = Vec::new();
        if let Some(value) = delta.x_millimeters {
            movement.push(format!("X{value:.3}"));
        }
        if let Some(value) = delta.y_millimeters {
            movement.push(format!("Y{value:.3}"));
        }
        if let Some(value) = delta.z_millimeters {
            movement.push(format!("Z{value:.3}"));
        }
        if movement.is_empty() {
            return Err(Error::InvalidMotion);
        }
        movement.push(format!("F{}", delta.feedrate_mm_per_min));
        self.command_accepted(
            access_code,
            fingerprint,
            gcode_payload(&jog_gcode(&movement.join(" "))),
        )
    }

    pub fn fan_set(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        fan: &str,
        speed_percent: u8,
    ) -> Result<FanResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Fan)?;
        if speed_percent > 100 {
            return Err(Error::Unsupported("fan speed above 100%"));
        }
        let status = self.status(access_code, fingerprint)?;
        let control = status
            .controls
            .fans
            .get(fan)
            .ok_or(Error::Unsupported("requested fan on this printer model"))?;
        if !control.controllable {
            return Err(Error::Unsupported("requested fan is telemetry only"));
        }
        let airduct = status
            .extensions
            .bambu_lan
            .as_ref()
            .is_some_and(|extension| extension.airduct_fans);
        let payload = fan_command_payload(airduct, fan, speed_percent)?;
        let report = self.exchange(access_code, fingerprint, payload, |report| {
            fan_speed_matches(report, fan, speed_percent, &self.effective_capabilities())
        })?;
        self.parse_status(&report)?;
        Ok(FanResult {
            fan: fan.to_owned(),
            speed_percent,
        })
    }

    pub fn light_set(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        light: &str,
        state: LightState,
    ) -> Result<LightResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Light)?;
        let status = self.status(access_code, fingerprint)?;
        let logical_light = match light {
            "lamp" | "chamber_light" | "chamber_light2" => "lamp",
            other => other,
        };
        let control = status
            .controls
            .lights
            .get(logical_light)
            .ok_or(Error::Unsupported("requested light on this printer model"))?;
        if !control.controllable {
            return Err(Error::Unsupported("requested light is telemetry only"));
        }
        let has_secondary_lamp = status.lights.contains_key("chamber_light2");
        let report = self.exchange(
            access_code,
            fingerprint,
            ledctrl_payload("chamber_light", state),
            |report| {
                light_state_is(report, "chamber_light", state)
                    || light_unsupported_on_model(report, "chamber_light")
            },
        )?;
        let report: Value = serde_json::from_slice(&report).map_err(|_| Error::InvalidResponse)?;
        if light_unsupported_on_model(&report, "chamber_light") {
            return Err(Error::Unsupported("requested light on this printer model"));
        }
        if has_secondary_lamp {
            self.exchange(
                access_code,
                fingerprint,
                ledctrl_payload("chamber_light2", state),
                |report| {
                    light_state_is(report, "chamber_light2", state)
                        || light_unsupported_on_model(report, "chamber_light2")
                },
            )?;
        }
        Ok(LightResult {
            light: logical_light.to_owned(),
            state,
        })
    }

    pub fn device_action(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        action: DeviceAction,
    ) -> Result<MotionResult, Error> {
        let class = match action {
            DeviceAction::Airduct { .. } => MutationClass::Fan,
            _ => MutationClass::Motion,
        };
        self.authorize_mutation(access_code, fingerprint, class)?;
        let status = self.status(access_code, fingerprint)?;
        let payload = device_action_payload(&status, action)?;
        self.command_accepted(access_code, fingerprint, payload)
    }

    pub fn speed_set(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        speed_profile: &str,
    ) -> Result<SpeedResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Speed)?;
        let level = match speed_profile {
            "silent" => 1,
            "standard" => 2,
            "sport" => 3,
            "ludicrous" => 4,
            _ => return Err(Error::InvalidSpeedProfile),
        };
        let payload = json!({
            "print": {
                "sequence_id": next_sequence_id(),
                "command": "print_speed",
                "param": level.to_string(),
            }
        })
        .to_string();
        self.exchange(access_code, fingerprint, payload, |report| {
            report
                .get("print")
                .and_then(Value::as_object)
                .and_then(|print| integer(print.get("spd_lvl")))
                == Some(level)
        })?;
        Ok(SpeedResult {
            speed_profile: speed_profile.to_owned(),
        })
    }

    pub fn ams_drying_set(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        ams_id: u32,
        request: &DryingRequest,
    ) -> Result<DryingResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::Drying)?;
        validate_drying_request(ams_id, request)?;
        let status = self.status(access_code, fingerprint)?;
        let unit = status
            .extensions
            .bambu_lan
            .as_ref()
            .and_then(|extension| extension.ams.as_ref())
            .and_then(|ams| ams.units.iter().find(|unit| unit.id == ams_id))
            .ok_or(Error::Unsupported("requested AMS unit on this printer"))?;
        let drying = unit
            .drying
            .as_ref()
            .ok_or(Error::Unsupported("drying on this AMS unit"))?;
        if !drying.controllable {
            return Err(Error::Unsupported(
                "remote AMS drying on this printer; start it from the printer screen",
            ));
        }
        let start = match request {
            DryingRequest::Stop if stop_is_noop(drying) => {
                return Ok(DryingResult {
                    ams_id,
                    active: false,
                });
            }
            DryingRequest::Stop => None,
            DryingRequest::Start {
                temperature_c,
                hours,
                filament,
            } => {
                if let Some(message) = start_block_reason(drying) {
                    return Err(Error::DryingBlocked(message));
                }
                Some((
                    *temperature_c,
                    *hours,
                    drying_filament(filament.as_deref(), unit)?,
                ))
            }
        };
        let payload = drying_payload(
            ams_id,
            start
                .as_ref()
                .map(|(temp, hours, filament)| (*temp, *hours, filament.as_str())),
        );
        let is_start = start.is_some();
        self.exchange(access_code, fingerprint, payload, |report| {
            drying_reached(report, ams_id, is_start)
        })?;
        Ok(DryingResult {
            ams_id,
            active: is_start,
        })
    }

    // A recent full report gathered during authorization is enough. Do not
    // introduce an MQTT dependency on an otherwise working FTPS upload.
    fn external_storage(&self) -> Option<ExternalStorage> {
        let cached = self.mqtt.try_lock().ok()?;
        let source = cached
            .as_ref()?
            .mqtt
            .status_sources
            .get(&StatusTransport::Lan)?;
        if source.full_observed_at?.elapsed() > self.profile.timeout() {
            return None;
        }
        external_storage(source.document.get("print")?.as_object()?)
    }

    pub fn file_roots(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<Vec<FileRoot>, Error> {
        let transport = self.ensure_storage_transport(access_code, fingerprint)?;
        let mut result = if transport == super::StorageTransport::Tunnel6000 {
            tunnel::Connection::open(&self.profile, access_code, fingerprint)?.roots()?
        } else {
            let mut ftp = FtpsConnection::open(&self.profile, access_code, fingerprint)?;
            let roots = ftp.storage_roots()?;
            ftp.quit();
            roots
        };
        if result
            .iter()
            .any(|root| matches!(root.name, "udisk" | "sdcard") && root.free_bytes.is_none())
            && self.external_storage().is_none()
        {
            let _ = self.status(access_code, fingerprint);
        }
        if let Some(hint) = self.external_storage() {
            hint.augment(&mut result);
        }
        Ok(result)
    }

    pub fn file_list(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        device_path: &str,
        recursive: bool,
    ) -> Result<FileList, Error> {
        let transport = self.ensure_storage_transport(access_code, fingerprint)?;
        let (storage, path) = storage_location(transport, device_path)?;
        if transport == super::StorageTransport::Tunnel6000 {
            if recursive && path != "/" {
                return Err(Error::Unsupported("recursive :6000 file listing"));
            }
            return tunnel::Connection::open(&self.profile, access_code, fingerprint)?
                .list(storage, &path);
        }
        let mut ftp = FtpsConnection::open(&self.profile, access_code, fingerprint)?;
        let logical_path = path;
        let (_, path) = ftp.resolve_path(storage, &logical_path)?;
        let result = if recursive {
            ftp.list_recursive(&path, &logical_path, storage)
        } else {
            ftp.list(&path, &logical_path, storage)
        }
        .map(|entries| FileList { entries });
        ftp.quit();
        self.trace_ftps("LIST", &path, result.as_ref().err());
        result
    }

    fn exchange_fresh(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        payload: String,
        predicate: impl Fn(&Value) -> bool,
    ) -> Result<Vec<u8>, Error> {
        self.exchange_fresh_on_port(
            access_code,
            fingerprint,
            super::MQTT_PORT,
            payload,
            predicate,
        )
    }

    fn exchange_fresh_on_port(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        port: u16,
        payload: String,
        predicate: impl Fn(&Value) -> bool,
    ) -> Result<Vec<u8>, Error> {
        let started = Instant::now();
        let label = format!("publish {}", self.profile.mqtt_topics().request);
        self.trace(TraceEvent::request("mqtt", label.as_str()).with_bytes(payload.len() as u64));
        let result = self.with_fresh_mqtt_on_port(access_code, fingerprint, port, |mqtt| {
            mqtt.exchange(payload, predicate)
        });
        match &result {
            Ok(report) => self.trace(
                TraceEvent::response("mqtt", label.as_str())
                    .with_outcome("ok")
                    .with_bytes(report.len() as u64)
                    .with_elapsed_ms(started.elapsed().as_millis() as u64),
            ),
            Err(error) => self.trace(
                TraceEvent::response("mqtt", label.as_str())
                    .with_outcome(error.to_string())
                    .with_elapsed_ms(started.elapsed().as_millis() as u64),
            ),
        }
        result
    }

    pub fn download_to(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        device_path: &str,
        destination: &mut dyn Write,
    ) -> Result<u64, Error> {
        let transport = self.ensure_storage_transport(access_code, fingerprint)?;
        let (storage, path) = storage_location(transport, device_path)?;
        if path == "/" {
            return Err(Error::InvalidDevicePath);
        }
        let _transfer = self.lock_storage_until(deadline_after(self.profile.timeout())?)?;
        if transport == super::StorageTransport::Tunnel6000 {
            return tunnel::Connection::open(&self.profile, access_code, fingerprint)?
                .download(&path, destination);
        }
        let mut ftp = FtpsConnection::open(&self.profile, access_code, fingerprint)?;
        let (_, path) = ftp.resolve_path(storage, &path)?;
        let result = ftp.download(&path, destination);
        ftp.quit();
        self.trace_ftps("RETR", &path, result.as_ref().err());
        result
    }

    pub fn thumbnail_to(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        device_path: &str,
        plate: u32,
        destination: &mut dyn Write,
    ) -> Result<u64, Error> {
        let transport = self.ensure_storage_transport(access_code, fingerprint)?;
        if transport != super::StorageTransport::Tunnel6000 {
            return Err(Error::Unsupported(":6000 SUB_FILE thumbnail"));
        }
        let (storage, path) = storage_location(transport, device_path)?;
        let _transfer = self.lock_storage_until(deadline_after(self.profile.timeout())?)?;
        let plate = plate.max(1);
        let paths = [
            format!("{path}#Metadata/plate_{plate}.png"),
            format!("{path}#Metadata/plate_no_light_{plate}.png"),
            format!("{path}#thumbnail"),
        ];
        tunnel::Connection::open(&self.profile, access_code, fingerprint)?.sub_file(
            storage,
            &paths,
            destination,
        )
    }

    pub fn upload_file(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        source: &Path,
        device_path: &str,
        overwrite: bool,
    ) -> Result<u64, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::FileWrite)?;
        let metadata = fs::metadata(source).map_err(|_| Error::LocalIo)?;
        if !metadata.is_file() {
            return Err(Error::LocalIo);
        }
        let transport = self.ensure_storage_transport(access_code, fingerprint)?;
        let (storage, path) = storage_location(transport, device_path)?;
        if path == "/" {
            return Err(Error::DirectoryDestination);
        }
        let _transfer = self.lock_storage_until(deadline_after(self.profile.timeout())?)?;
        if transport == super::StorageTransport::Tunnel6000 {
            let mut connection = tunnel::Connection::open(&self.profile, access_code, fingerprint)?;
            let mut roots = connection.roots()?;
            if let Some(hint) = self.external_storage() {
                hint.augment(&mut roots);
            }
            if let Some(root) = roots.iter().find(|root| root.name == storage) {
                validate_storage(root.writable, root.free_bytes, metadata.len())?;
            }
            if !overwrite {
                let exists = connection
                    .list(storage, "/")?
                    .entries
                    .into_iter()
                    .any(|entry| entry.path == path || entry.name == path.trim_start_matches('/'));
                if exists {
                    return Err(Error::FileAlreadyExists);
                }
            }
            return connection.upload(storage, source, path.trim_start_matches('/'));
        }
        let mut ftp = FtpsConnection::open(&self.profile, access_code, fingerprint)?;
        let (mount, path) = ftp.resolve_path(storage, &path)?;
        let result = (|| {
            if let Some(hint) = self.external_storage()
                && hint.matches(mount)
            {
                validate_storage(!hint.read_only, hint.free, metadata.len())?;
            }
            if !overwrite && ftp.file_exists(&path)? {
                return Err(Error::FileAlreadyExists);
            }
            let mut source = File::open(source).map_err(|_| Error::LocalIo)?;
            ftp.upload(&path, &mut source, metadata.len())
        })();
        ftp.quit();
        self.trace_ftps("STOR", &path, result.as_ref().err());
        result
    }

    pub fn delete_file(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        device_path: &str,
    ) -> Result<(), Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::FileWrite)?;
        let transport = self.ensure_storage_transport(access_code, fingerprint)?;
        let (storage, path) = storage_location(transport, device_path)?;
        if path == "/" {
            return Err(Error::InvalidDevicePath);
        }
        if transport == super::StorageTransport::Tunnel6000 {
            return tunnel::Connection::open(&self.profile, access_code, fingerprint)?
                .delete(storage, path.trim_start_matches('/'));
        }
        let mut ftp = FtpsConnection::open(&self.profile, access_code, fingerprint)?;
        let (_, path) = ftp.resolve_path(storage, &path)?;
        let result = ftp.command(&format!("DELE {path}")).and_then(|reply| {
            if matches!(reply.code, 250 | 251) {
                Ok(())
            } else {
                Err(Error::FileTransfer)
            }
        });
        ftp.quit();
        self.trace_ftps("DELE", &path, result.as_ref().err());
        result
    }

    /// Records one summary event per FTPS operation; the underlying
    /// connection issues several control-channel commands per call, which is
    /// more detail than a diagnostics trace needs.
    fn trace_ftps(&self, command: &str, path: &str, error: Option<&Error>) {
        let label = format!("{command} {path}");
        let event = match error {
            None => TraceEvent::response("ftps", label).with_outcome("ok"),
            Some(error) => TraceEvent::response("ftps", label).with_outcome(error.to_string()),
        };
        self.trace(event);
    }

    fn job_control(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        command: &str,
        states: &[PrinterState],
    ) -> Result<JobResult, Error> {
        self.authorize_mutation(access_code, fingerprint, MutationClass::PrintControl)?;
        let payload = json!({
            "print": {
                "sequence_id": next_sequence_id(),
                "command": command,
            }
        })
        .to_string();
        let report = self.exchange(access_code, fingerprint, payload, |report| {
            report_state_is(report, states)
        })?;
        Ok(JobResult {
            state: self.parse_status(&report)?.state,
        })
    }

    fn command_accepted(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        payload: String,
    ) -> Result<MotionResult, Error> {
        self.exchange(access_code, fingerprint, payload, is_full_report)?;
        Ok(MotionResult {
            state: MotionState::Accepted,
        })
    }

    fn exchange(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        payload: String,
        predicate: impl Fn(&Value) -> bool,
    ) -> Result<Vec<u8>, Error> {
        let started = Instant::now();
        let label = format!("publish {}", self.profile.mqtt_topics().request);
        self.trace(TraceEvent::request("mqtt", label.as_str()).with_bytes(payload.len() as u64));
        let result = self.with_mqtt(access_code, fingerprint, |mqtt| {
            mqtt.exchange(payload, predicate)
        });
        match &result {
            Ok(report) => self.trace(
                TraceEvent::response("mqtt", label.as_str())
                    .with_outcome("ok")
                    .with_bytes(report.len() as u64)
                    .with_elapsed_ms(started.elapsed().as_millis() as u64),
            ),
            Err(error) => self.trace(
                TraceEvent::response("mqtt", label.as_str())
                    .with_outcome(error.to_string())
                    .with_elapsed_ms(started.elapsed().as_millis() as u64),
            ),
        }
        result
    }

    fn trace(&self, event: TraceEvent) {
        if let Some(tracer) = &self.profile.tracer {
            tracer.record(event);
        }
    }

    fn with_mqtt<T>(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        operation: impl FnOnce(&mut MqttConnection) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let access_code = valid_access_code(access_code)?;
        validate_pin(&self.profile, fingerprint)?;
        let identity = self
            .profile
            .connection_identity(Some(access_code), fingerprint);
        let deadline = deadline_after(self.profile.timeout())?;
        let mut cached = self.lock_mqtt_until(deadline)?;
        if let Some(mqtt) = matching_cached_connection(&mut cached, identity) {
            mqtt.deadline = deadline;
            return match operation(mqtt) {
                Ok(result) => Ok(result),
                Err(error) => {
                    *cached = None;
                    Err(error)
                }
            };
        }

        remaining(deadline)?;
        let connector = tls_connector()?;
        let (stream, _) = open_tls(
            &connector,
            &self.profile,
            super::MQTT_PORT,
            fingerprint,
            true,
            deadline,
        )?;
        let mut mqtt = MqttConnection::new(stream, self.profile.mqtt_topics(), deadline);
        if let Err(error) = mqtt.connect(access_code).and_then(|_| mqtt.subscribe()) {
            mqtt.disconnect();
            return Err(error);
        }
        let result = operation(&mut mqtt);
        match result {
            Ok(result) => {
                *cached = Some(CachedConnection { identity, mqtt });
                Ok(result)
            }
            Err(error) => {
                mqtt.disconnect();
                Err(error)
            }
        }
    }

    fn with_fresh_mqtt_on_port<T>(
        &self,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
        port: u16,
        operation: impl FnOnce(&mut MqttConnection) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let deadline = deadline_after(self.profile.timeout())?;
        let access_code = valid_access_code(access_code)?;
        validate_pin(&self.profile, fingerprint)?;
        let connector = tls_connector()?;
        let (stream, _) = open_tls(&connector, &self.profile, port, fingerprint, true, deadline)?;
        let mut mqtt = MqttConnection::new(stream, self.profile.mqtt_topics(), deadline);
        if let Err(error) = mqtt.connect(access_code).and_then(|_| mqtt.subscribe()) {
            mqtt.disconnect();
            return Err(error);
        }
        let result = operation(&mut mqtt);
        mqtt.disconnect();
        result
    }

    fn lock_mqtt_until(
        &self,
        deadline: Instant,
    ) -> Result<MutexGuard<'_, Option<CachedConnection>>, Error> {
        loop {
            match self.mqtt.try_lock() {
                Ok(cached) => return Ok(cached),
                Err(TryLockError::Poisoned(error)) => return Ok(error.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    std::thread::sleep(remaining(deadline)?.min(Duration::from_millis(1)));
                }
            }
        }
    }

    fn lock_storage_until(&self, deadline: Instant) -> Result<MutexGuard<'_, ()>, Error> {
        loop {
            match self.storage_gate.try_lock() {
                Ok(storage) => return Ok(storage),
                Err(TryLockError::Poisoned(error)) => return Ok(error.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    std::thread::sleep(remaining(deadline)?.min(Duration::from_millis(1)));
                }
            }
        }
    }
}

fn storage_gate(profile: &Profile) -> Arc<Mutex<()>> {
    let registry = STORAGE_GATES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut registry = registry.lock().unwrap_or_else(|error| error.into_inner());
    registry.retain(|_, gate| gate.strong_count() > 0);
    let key = profile.serial().trim().to_ascii_uppercase();
    if let Some(gate) = registry.get(&key).and_then(Weak::upgrade) {
        return gate;
    }
    let gate = Arc::new(Mutex::new(()));
    registry.insert(key, Arc::downgrade(&gate));
    gate
}

fn validate_pin(profile: &Profile, fingerprint: Option<&str>) -> Result<(), Error> {
    if !profile.insecure() && !is_valid_tls_fingerprint(fingerprint.unwrap_or_default()) {
        return Err(Error::Pin(TlsPinError::MissingOrInvalid));
    }
    Ok(())
}

fn valid_access_code(access_code: Option<&str>) -> Result<&str, Error> {
    let access_code = access_code
        .filter(|value| !value.is_empty())
        .ok_or(Error::MissingAccessCode)?;
    if access_code.len() > u16::MAX as usize || access_code.chars().any(char::is_control) {
        return Err(Error::InvalidAccessCode);
    }
    Ok(access_code)
}

fn deadline_after(timeout: Duration) -> Result<Instant, Error> {
    Instant::now().checked_add(timeout).ok_or(Error::Timeout)
}

pub(super) fn tls_connector() -> Result<SslConnector, Error> {
    let mut builder = SslConnector::builder(SslMethod::tls_client()).map_err(|_| Error::Tls)?;
    // Bambu LAN uses a self-signed leaf on an old TLS stack. The leaf is always
    // pinned below before credentials or data are sent unless the profile is
    // explicit, so platform CA checks and OpenSSL's policy level are relaxed.
    builder.set_verify(SslVerifyMode::NONE);
    builder.set_security_level(0);
    // TLS 1.2 keeps the session id that the printer's FTP server requires to
    // accept a data connection; 1.3 tickets arrive too late to be reused.
    builder
        .set_max_proto_version(Some(SslVersion::TLS1_2))
        .map_err(|_| Error::Tls)?;
    Ok(builder.build())
}

pub(super) fn open_tls(
    connector: &SslConnector,
    profile: &Profile,
    port: u16,
    expected_fingerprint: Option<&str>,
    verify_pin: bool,
    deadline: Instant,
) -> Result<(SslStream<TcpStream>, String), Error> {
    let socket = resolve_and_connect(profile.host(), port, deadline)?;
    open_tls_socket(
        connector,
        profile,
        socket,
        expected_fingerprint,
        verify_pin,
        deadline,
        None,
    )
}

/// Completes a TLS handshake on a connected socket and returns the leaf pin.
///
/// `session` resumes an established TLS session, which the printer's FTP server
/// requires before it will accept a passive data connection.
fn open_tls_socket(
    connector: &SslConnector,
    profile: &Profile,
    socket: TcpStream,
    expected_fingerprint: Option<&str>,
    verify_pin: bool,
    deadline: Instant,
    session: Option<&SslSessionRef>,
) -> Result<(SslStream<TcpStream>, String), Error> {
    set_socket_timeout(&socket, deadline)?;
    let mut ssl = connector
        .configure()
        .and_then(|configuration| {
            configuration
                .verify_hostname(false)
                .into_ssl(profile.serial())
        })
        .map_err(|_| Error::Tls)?;
    if let Some(session) = session {
        // SAFETY: the session was produced by a live connection built from this
        // same connector, which is what OpenSSL requires to resume it.
        unsafe { ssl.set_session(session) }.map_err(|_| Error::Tls)?;
    }
    let mut connection = SslStream::new(ssl, socket).map_err(|_| Error::Tls)?;
    connection
        .connect()
        .map_err(|error| match error.io_error() {
            Some(error) if is_timeout(error) => Error::Timeout,
            _ => Error::Tls,
        })?;
    let certificate = connection
        .ssl()
        .peer_certificate()
        .ok_or(Error::MissingCertificate)?;
    let certificate_serial_matches = certificate
        .subject_name()
        .entries_by_nid(openssl::nid::Nid::COMMONNAME)
        .filter_map(|entry| entry.data().to_string().ok())
        .any(|common_name| common_name == profile.serial());
    if !profile.insecure() && !certificate_serial_matches {
        return Err(Error::CertificateIdentity);
    }
    let certificate = certificate.to_der().map_err(|_| Error::Tls)?;
    let actual_fingerprint = tls_fingerprint(&certificate);
    if verify_pin && !profile.insecure() {
        verify_tls_fingerprint(
            false,
            expected_fingerprint.unwrap_or_default(),
            &certificate,
        )?;
    }
    Ok((connection, actual_fingerprint))
}

fn resolve_and_connect(host: &str, port: u16, deadline: Instant) -> Result<TcpStream, Error> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|_| Error::Connection)?;
    let mut last_error = None;
    for address in addresses {
        let remaining = remaining(deadline)?;
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => {
                set_socket_timeout(&stream, deadline)?;
                return Ok(stream);
            }
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) if is_timeout(&error) => Err(Error::Timeout),
        Some(_) | None => Err(Error::Connection),
    }
}

fn connect_socket(address: SocketAddr, deadline: Instant) -> Result<TcpStream, Error> {
    let stream = TcpStream::connect_timeout(&address, remaining(deadline)?).map_err(|error| {
        if is_timeout(&error) {
            Error::Timeout
        } else {
            Error::Connection
        }
    })?;
    set_socket_timeout(&stream, deadline)?;
    Ok(stream)
}

fn set_socket_timeout(socket: &TcpStream, deadline: Instant) -> Result<(), Error> {
    set_socket_idle_timeout(socket, remaining(deadline)?)
}

/// Bounds how long a single read or write may stall, rather than how long the
/// whole operation may take, so bulk transfers are not cut off mid-file.
pub(super) fn set_socket_idle_timeout(socket: &TcpStream, timeout: Duration) -> Result<(), Error> {
    socket
        .set_read_timeout(Some(timeout))
        .and_then(|_| socket.set_write_timeout(Some(timeout)))
        .map_err(|_| Error::Connection)
}

fn remaining(deadline: Instant) -> Result<Duration, Error> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .ok_or(Error::Timeout)
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// An authenticated, subscribed MQTT session kept alive across polls by a
/// caller (see [`Client::poll_status`]) instead of reconnecting each time.
/// Opaque outside this module: callers only ever pass it back in unchanged.
struct CachedConnection {
    identity: [u8; 32],
    mqtt: MqttConnection,
}

fn matching_cached_connection(
    cached: &mut Option<CachedConnection>,
    identity: [u8; 32],
) -> Option<&mut MqttConnection> {
    if cached
        .as_ref()
        .is_some_and(|connection| connection.identity != identity)
    {
        *cached = None;
    }
    cached.as_mut().map(|connection| &mut connection.mqtt)
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum StatusTransport {
    Lan,
    // The arbitration path is ready before the optional cloud connector.
    #[allow(dead_code)]
    Cloud,
}

impl StatusTransport {
    fn as_str(self) -> &'static str {
        match self {
            Self::Lan => "lan",
            Self::Cloud => "cloud",
        }
    }
}

struct SourceStatus {
    document: Value,
    observed_at: Instant,
    full_observed_at: Option<Instant>,
}

struct MqttConnection {
    stream: SslStream<TcpStream>,
    topics: MqttTopics,
    deadline: Instant,
    pending: Vec<u8>,
    connected: bool,
    status_document: Option<Value>,
    status_sources: BTreeMap<StatusTransport, SourceStatus>,
    active_status_source: Option<StatusTransport>,
    last_pushall_at: Option<Instant>,
    last_pushing_start_at: Option<Instant>,
    status_decode_errors: u8,
    status_resync_required: bool,
    device_info: Option<Value>,
}

impl MqttConnection {
    fn new(stream: SslStream<TcpStream>, topics: MqttTopics, deadline: Instant) -> Self {
        Self {
            stream,
            topics,
            deadline,
            pending: Vec::new(),
            connected: false,
            status_document: None,
            status_sources: BTreeMap::new(),
            active_status_source: None,
            last_pushall_at: None,
            last_pushing_start_at: None,
            status_decode_errors: 0,
            status_resync_required: false,
            device_info: None,
        }
    }

    fn connect(&mut self, access_code: &str) -> Result<(), Error> {
        let mut payload = Vec::new();
        mqtt_string(&mut payload, "MQTT")?;
        payload.extend_from_slice(&[4, 0b1100_0010]);
        // Keepalive is disabled: a connection lives for one operation and this
        // client never sends PINGREQ, so a long timeout must not be dropped.
        payload.extend_from_slice(&0_u16.to_be_bytes());
        mqtt_string(&mut payload, &format!("melt-{:016x}", next_sequence()))?;
        mqtt_string(&mut payload, MQTT_USERNAME)?;
        mqtt_string(&mut payload, access_code)?;
        self.write_packet(0x10, &payload)?;

        let packet = self
            .read_packet_until(self.deadline)?
            .ok_or(Error::Timeout)?;
        if packet.kind != 0x20 || packet.payload.len() != 2 {
            return Err(Error::InvalidResponse);
        }
        match packet.payload[1] {
            0 => {
                self.connected = true;
                Ok(())
            }
            4 | 5 => Err(Error::Authentication),
            _ => Err(Error::InvalidResponse),
        }
    }

    fn subscribe(&mut self) -> Result<(), Error> {
        let mut payload = Vec::new();
        payload.extend_from_slice(&1_u16.to_be_bytes());
        mqtt_string(&mut payload, &self.topics.report)?;
        payload.push(0);
        self.write_packet(0x82, &payload)?;
        let packet = self
            .read_packet_until(self.deadline)?
            .ok_or(Error::Timeout)?;
        if packet.kind != 0x90
            || packet.payload.len() < 3
            || packet.payload[..2] != 1_u16.to_be_bytes()
            || packet.payload[2] == 0x80
        {
            return Err(Error::InvalidResponse);
        }
        Ok(())
    }

    fn publish(&mut self, payload: &str) -> Result<(), Error> {
        let mut packet = Vec::new();
        mqtt_string(&mut packet, &self.topics.request)?;
        packet.extend_from_slice(payload.as_bytes());
        self.write_packet(0x30, &packet)
    }

    fn query_version(&mut self) -> Result<Value, Error> {
        if let Some(info) = self.device_info.clone() {
            return Ok(info);
        }
        let mut attempts = 0_u8;
        let mut retry_at = Instant::now();
        loop {
            if Instant::now() >= retry_at && attempts < VERSION_MAX_ATTEMPTS {
                let payload = json!({"info": {
                    "sequence_id": next_sequence_id(),
                    "command": "get_version"
                }})
                .to_string();
                self.publish(&payload)?;
                attempts += 1;
                retry_at = Instant::now() + VERSION_RETRY_INTERVAL;
            }
            let wait_until = self.deadline.min(retry_at);
            match self.read_packet_until(wait_until)? {
                Some(packet) if packet.kind >> 4 == 3 => {
                    let report = mqtt_publish_payload(packet.kind, &packet.payload)?;
                    let Ok(value) = serde_json::from_slice::<Value>(&report) else {
                        continue;
                    };
                    self.accumulate_status(&value);
                    if let Some(info) = version_info(&value) {
                        self.device_info = Some(info.clone());
                        return Ok(info);
                    }
                }
                Some(_) => {}
                None if Instant::now() >= self.deadline => return Err(Error::Timeout),
                None if attempts >= VERSION_MAX_ATTEMPTS => return Err(Error::InvalidResponse),
                None => {}
            }
        }
    }

    fn query_history(&mut self) -> Result<Value, Error> {
        let sequence_id = next_sequence_id();
        let payload = json!({"upgrade": {
            "sequence_id": sequence_id,
            "command": "get_history"
        }})
        .to_string();
        self.publish(&payload)?;
        let deadline = self.deadline;
        loop {
            match self.read_packet_until(self.deadline.min(deadline))? {
                Some(packet) if packet.kind >> 4 == 3 => {
                    let report = mqtt_publish_payload(packet.kind, &packet.payload)?;
                    let Ok(value) = serde_json::from_slice::<Value>(&report) else {
                        continue;
                    };
                    let Some(upgrade) = value.get("upgrade").and_then(Value::as_object) else {
                        continue;
                    };
                    // A status stream can contain an older upgrade envelope
                    // while this request is in flight. Only accept the
                    // response correlated to this command; otherwise an
                    // unrelated empty catalogue masks the real response.
                    if upgrade.get("sequence_id").and_then(Value::as_str)
                        != Some(sequence_id.as_str())
                        || upgrade.get("command").and_then(Value::as_str) != Some("get_history")
                    {
                        continue;
                    }
                    if upgrade
                        .get("result")
                        .and_then(Value::as_str)
                        .is_some_and(|result| result != "success")
                    {
                        return Err(Error::CommandRejected);
                    }
                    if upgrade.get("firmware_optional").is_some() {
                        return Ok(value);
                    }
                }
                Some(_) => {}
                None if Instant::now() >= deadline => return Err(Error::Timeout),
                None => {}
            }
        }
    }

    fn exchange(
        &mut self,
        command: String,
        predicate: impl Fn(&Value) -> bool,
    ) -> Result<Vec<u8>, Error> {
        let correlation = command_correlation(command.as_bytes());
        let is_status_poll = is_pushall_payload(command.as_bytes());
        let starting = correlation.as_ref().is_some_and(|c| {
            c.section == "print" && matches!(c.command.as_str(), "project_file" | "gcode_file")
        });
        let skipping = correlation
            .as_ref()
            .is_some_and(|c| c.section == "print" && c.command == "skip_objects");
        if is_status_poll || starting || skipping {
            self.drain_stale_packets()?;
        }
        let mut preparing = false;
        if is_status_poll {
            self.last_pushall_at = Some(Instant::now());
        }
        let mut acknowledged = is_status_poll;
        self.publish(&command)?;
        let refresh = if is_status_poll {
            command
        } else {
            let refresh = pushall_payload(next_sequence());
            self.publish(&refresh)?;
            refresh
        };
        let mut retry_at = Instant::now() + PUSHALL_INTERVAL;
        // Status received while a control is pending is useful for proving
        // the requested outcome, but must not overwrite the shared snapshot
        // until that outcome and the command acknowledgement are both known.
        let mut pending_status: Option<(Vec<u8>, Value)> = None;

        loop {
            let wait_until = self.deadline.min(retry_at);
            match self.read_packet_until(wait_until)? {
                Some(packet) if packet.kind >> 4 == 3 => {
                    let report = mqtt_publish_payload(packet.kind, &packet.payload)?;
                    // Unrelated or malformed reports are ignored rather than
                    // failing the exchange, matching payload_sequence_id.
                    let Ok(value) = serde_json::from_slice::<Value>(&report) else {
                        self.record_status_decode_failure();
                        continue;
                    };
                    let accumulated = is_status_poll && self.accumulate_status(&value);
                    command_rejection(&value, correlation.as_ref())?;
                    acknowledged |= report_matches_command(&value, correlation.as_ref());
                    if is_status_poll && accumulated && predicate(&value) {
                        // `print.push_status` owns its sequence namespace and
                        // is not an acknowledgement of `pushing.pushall`.
                        return Ok(report);
                    }
                    if skipping
                        && status_report_kind(&value).is_some()
                        && matches!(
                            reported_job_state(&value),
                            Some("FAILED" | "IDLE" | "FINISH" | "PREPARE" | "SLICING")
                        )
                    {
                        return Err(Error::CommandRejected);
                    }
                    if starting && status_report_kind(&value).is_some() {
                        match reported_job_state(&value) {
                            Some("PREPARE" | "SLICING") => {
                                preparing = true;
                                pending_status = None;
                            }
                            Some("FAILED" | "IDLE" | "FINISH")
                                if preparing || pending_status.is_some() =>
                            {
                                return Err(Error::StartAborted);
                            }
                            _ => {}
                        }
                    }
                    if !is_status_poll && predicate(&value) {
                        pending_status = Some((report, value));
                    }
                    if acknowledged && let Some((report, value)) = pending_status.take() {
                        self.accumulate_status(&value);
                        return Ok(report);
                    }
                }
                Some(_) => {}
                None if Instant::now() >= self.deadline && starting => {
                    return Err(Error::StartUnconfirmed);
                }
                None if Instant::now() >= self.deadline => return Err(Error::Timeout),
                None => {
                    self.publish(&refresh)?;
                    retry_at = Instant::now() + PUSHALL_INTERVAL;
                }
            }
        }
    }

    fn poll_stream_status(&mut self, recovery: String) -> Result<StreamPoll, Error> {
        let quiet_until = self.deadline.min(Instant::now() + MQTT_DRAIN_QUIET_WINDOW);
        let mut updated = false;
        loop {
            match self.read_packet_until(quiet_until)? {
                Some(packet) if packet.kind >> 4 == 3 => {
                    let report = mqtt_publish_payload(packet.kind, &packet.payload)?;
                    let Ok(value) = serde_json::from_slice::<Value>(&report) else {
                        self.record_status_decode_failure();
                        continue;
                    };
                    updated |= self.accumulate_status(&value);
                }
                Some(_) => {}
                None => break,
            }
        }

        if self.status_resync_required {
            self.publish_pushall_if_due(&recovery)?;
            return if self.status_sources.contains_key(&StatusTransport::Lan) {
                Ok(StreamPoll::Recovering)
            } else {
                Err(Error::InvalidResponse)
            };
        }

        let lan_status = self.status_sources.get(&StatusTransport::Lan);
        if updated
            || lan_status.is_some_and(|status| {
                Instant::now().saturating_duration_since(status.observed_at) < STATUS_STREAM_SILENCE
            })
        {
            if lan_status
                .and_then(|status| status.full_observed_at)
                .is_some_and(|observed| {
                    Instant::now().saturating_duration_since(observed)
                        >= STATUS_FULL_REFRESH_INTERVAL
                })
            {
                self.publish_pushall_if_due(&recovery)?;
            }
            return self.status_snapshot().map(StreamPoll::Fresh);
        }

        let silence =
            lan_status.map(|status| Instant::now().saturating_duration_since(status.observed_at));
        if lan_status.is_none() {
            self.exchange(recovery, is_full_report)?;
            return self.status_snapshot().map(StreamPoll::Fresh);
        }
        self.publish_pushall_if_due(&recovery)?;
        if silence.is_some_and(|elapsed| elapsed >= STATUS_STREAM_START_AFTER)
            && !self.supports_mqtt_alive()
        {
            self.publish_pushing_start_if_due()?;
        }
        if silence.is_some_and(|elapsed| elapsed >= STATUS_STREAM_OFFLINE_AFTER) {
            return Err(Error::Timeout);
        }
        Ok(StreamPoll::Recovering)
    }

    fn publish_pushall_if_due(&mut self, payload: &str) -> Result<(), Error> {
        if self
            .last_pushall_at
            .is_some_and(|sent| Instant::now().saturating_duration_since(sent) < PUSHALL_INTERVAL)
        {
            return Ok(());
        }
        self.publish(payload)?;
        self.last_pushall_at = Some(Instant::now());
        Ok(())
    }

    fn publish_pushing_start_if_due(&mut self) -> Result<(), Error> {
        if self.last_pushing_start_at.is_some_and(|sent| {
            Instant::now().saturating_duration_since(sent) < PUSHING_START_INTERVAL
        }) {
            return Ok(());
        }
        let payload = serde_json::to_string(&json!({"pushing": {
            "sequence_id": next_sequence().to_string(),
            "command": "start"
        }}))
        .map_err(|_| Error::InvalidResponse)?;
        self.publish(&payload)?;
        self.last_pushing_start_at = Some(Instant::now());
        Ok(())
    }

    fn supports_mqtt_alive(&self) -> bool {
        self.status_sources
            .get(&StatusTransport::Lan)
            .map(|status| &status.document)
            .and_then(|document| document.get("print"))
            .and_then(Value::as_object)
            .and_then(|print| print.get("support_mqtt_alive"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    fn accumulate_status(&mut self, report: &Value) -> bool {
        self.accumulate_status_from_at(StatusTransport::Lan, report, Instant::now())
    }

    fn accumulate_status_from_at(
        &mut self,
        source: StatusTransport,
        report: &Value,
        observed_at: Instant,
    ) -> bool {
        let Some(kind) = status_report_kind(report) else {
            return false;
        };
        let candidate = match kind {
            StatusReportKind::Full => report.clone(),
            StatusReportKind::Delta => {
                let Some(mut document) = self
                    .status_sources
                    .get(&source)
                    .map(|status| status.document.clone())
                else {
                    return false;
                };
                merge_status_delta(&mut document, report);
                document
            }
        };
        if parse_status_value(&candidate).is_err() {
            self.record_status_decode_failure();
            return false;
        }
        let full_observed_at = if kind == StatusReportKind::Full {
            Some(observed_at)
        } else {
            self.status_sources
                .get(&source)
                .and_then(|status| status.full_observed_at)
        };
        self.status_sources.insert(
            source,
            SourceStatus {
                document: candidate.clone(),
                observed_at,
                full_observed_at,
            },
        );
        let promote = self
            .active_status_source
            .and_then(|active| self.status_sources.get(&active))
            .is_none_or(|active| observed_at >= active.observed_at);
        if promote {
            self.status_document = Some(candidate);
            self.active_status_source = Some(source);
        }
        self.status_decode_errors = 0;
        self.status_resync_required = false;
        true
    }

    fn record_status_decode_failure(&mut self) {
        self.status_decode_errors = self.status_decode_errors.saturating_add(1);
        if self.status_decode_errors > STATUS_DECODE_ERROR_BUDGET {
            self.status_resync_required = true;
        }
    }

    fn status_snapshot(&self) -> Result<Vec<u8>, Error> {
        let document = self
            .status_document
            .as_ref()
            .ok_or(Error::InvalidResponse)?;
        parse_status_value(document)?;
        let mut snapshot = document.clone();
        if let Some(source) = self.active_status_source
            && let Some(root) = snapshot.as_object_mut()
        {
            root.insert("_melt".into(), json!({"status_transport": source.as_str()}));
        }
        serde_json::to_vec(&snapshot).map_err(|_| Error::InvalidResponse)
    }

    /// Clears reports received before a new status request is published. Bambu
    /// pushall reports do not consistently echo their sequence id, so request
    /// ordering is the only reliable freshness boundary for status polls.
    fn drain_stale_packets(&mut self) -> Result<(), Error> {
        let until = self.deadline.min(Instant::now() + MQTT_DRAIN_QUIET_WINDOW);
        loop {
            match self.read_packet_until(until)? {
                Some(_) => {}
                None if self.pending.is_empty() => return Ok(()),
                // Reusing a stream with half of an old packet would allow that
                // report to complete after publish and cross the freshness
                // boundary. Force the caller to reconnect instead.
                None => return Err(Error::Connection),
            }
        }
    }

    fn write_packet(&mut self, kind: u8, payload: &[u8]) -> Result<(), Error> {
        set_socket_timeout(self.stream.get_ref(), self.deadline)?;
        let mut packet = Vec::with_capacity(payload.len() + 5);
        packet.push(kind);
        mqtt_remaining_length(&mut packet, payload.len())?;
        packet.extend_from_slice(payload);
        self.stream.write_all(&packet).map_err(map_io)?;
        self.stream.flush().map_err(map_io)
    }

    /// Reads the next packet, buffering partial ones.
    ///
    /// A read timeout may land in the middle of a packet, so consumed bytes are
    /// kept: resuming a fresh `read_exact` there would desynchronize the stream.
    fn read_packet_until(&mut self, until: Instant) -> Result<Option<MqttPacket>, Error> {
        loop {
            if let Some(packet) = take_mqtt_packet(&mut self.pending)? {
                return Ok(Some(packet));
            }
            let timeout = match until.checked_duration_since(Instant::now()) {
                Some(timeout) if !timeout.is_zero() => timeout,
                _ => return Ok(None),
            };
            set_socket_idle_timeout(self.stream.get_ref(), timeout)?;
            let mut buffer = [0; 8192];
            match self.stream.read(&mut buffer) {
                Ok(0) => return Err(Error::Connection),
                Ok(read) => self.pending.extend_from_slice(&buffer[..read]),
                Err(error) if is_timeout(&error) => return Ok(None),
                Err(error) => return Err(map_io(error)),
            }
        }
    }

    fn disconnect(&mut self) {
        if !self.connected {
            return;
        }
        self.connected = false;
        // An eviction must not hold a pool lock until the operation deadline.
        // Give the best-effort MQTT DISCONNECT a small, independent budget.
        self.deadline = Instant::now() + Duration::from_millis(100);
        let _ = self.write_packet(0xe0, &[]);
    }
}

enum StreamPoll {
    Fresh(Vec<u8>),
    Recovering,
}

impl Drop for MqttConnection {
    fn drop(&mut self) {
        self.disconnect();
    }
}

struct MqttPacket {
    kind: u8,
    payload: Vec<u8>,
}

fn mqtt_string(packet: &mut Vec<u8>, value: &str) -> Result<(), Error> {
    let bytes = value.as_bytes();
    let length = u16::try_from(bytes.len()).map_err(|_| Error::InvalidResponse)?;
    packet.extend_from_slice(&length.to_be_bytes());
    packet.extend_from_slice(bytes);
    Ok(())
}

fn mqtt_remaining_length(packet: &mut Vec<u8>, mut length: usize) -> Result<(), Error> {
    if length > MAX_MQTT_PACKET_SIZE {
        return Err(Error::InvalidResponse);
    }
    loop {
        let mut byte = u8::try_from(length % 128).map_err(|_| Error::InvalidResponse)?;
        length /= 128;
        if length > 0 {
            byte |= 0x80;
        }
        packet.push(byte);
        if length == 0 {
            return Ok(());
        }
    }
}

/// Removes the next complete packet from `buffer`, leaving partial ones behind.
fn take_mqtt_packet(buffer: &mut Vec<u8>) -> Result<Option<MqttPacket>, Error> {
    let Some(kind) = buffer.first().copied() else {
        return Ok(None);
    };
    let mut length = 0usize;
    let mut multiplier = 1usize;
    for index in 0..4 {
        let Some(encoded) = buffer.get(1 + index).copied() else {
            return Ok(None);
        };
        length += usize::from(encoded & 0x7f) * multiplier;
        if encoded & 0x80 == 0 {
            if length > MAX_MQTT_PACKET_SIZE {
                return Err(Error::InvalidResponse);
            }
            let start = 2 + index;
            let end = start + length;
            if buffer.len() < end {
                return Ok(None);
            }
            let payload = buffer[start..end].to_vec();
            buffer.drain(..end);
            return Ok(Some(MqttPacket { kind, payload }));
        }
        multiplier *= 128;
    }
    Err(Error::InvalidResponse)
}

fn mqtt_publish_payload(header: u8, payload: &[u8]) -> Result<Vec<u8>, Error> {
    if payload.len() < 2 {
        return Err(Error::InvalidResponse);
    }
    let topic_length = usize::from(u16::from_be_bytes([payload[0], payload[1]]));
    let mut offset = 2usize
        .checked_add(topic_length)
        .ok_or(Error::InvalidResponse)?;
    if offset > payload.len() {
        return Err(Error::InvalidResponse);
    }
    let qos = (header >> 1) & 0b11;
    if qos == 3 {
        return Err(Error::InvalidResponse);
    }
    if qos > 0 {
        offset = offset.checked_add(2).ok_or(Error::InvalidResponse)?;
    }
    payload
        .get(offset..)
        .map(ToOwned::to_owned)
        .ok_or(Error::InvalidResponse)
}

/// Fails the exchange when the printer refuses the command we just sent.
fn command_rejection(
    report: &Value,
    correlation: Option<&CommandCorrelation>,
) -> Result<(), Error> {
    let Some(command) = matching_command_envelope(report, correlation) else {
        return Ok(());
    };
    if !string(command.get("result")).is_some_and(|result| result.eq_ignore_ascii_case("fail")) {
        return Ok(());
    }
    let reason = string(command.get("reason")).unwrap_or_default();
    if integer(command.get("err_code")) == Some(84_033_543)
        || integer(command.get("errno")) == Some(84_033_543)
        || reason.to_ascii_lowercase().contains("verification failed")
    {
        return Err(Error::UnsignedCommand);
    }
    Err(Error::CommandRejected)
}

fn report_matches_command(report: &Value, correlation: Option<&CommandCorrelation>) -> bool {
    matching_command_envelope(report, correlation).is_some()
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct CommandCorrelation {
    section: String,
    command: String,
    sequence: String,
}

fn command_correlation(payload: &[u8]) -> Option<CommandCorrelation> {
    let value: Value = serde_json::from_slice(payload).ok()?;
    ["print", "system", "pushing", "info"]
        .into_iter()
        .find_map(|section| {
            let envelope = value.get(section)?.as_object()?;
            Some(CommandCorrelation {
                section: section.to_owned(),
                command: envelope.get("command")?.as_str()?.to_owned(),
                sequence: envelope.get("sequence_id")?.as_str()?.to_owned(),
            })
        })
}

fn matching_command_envelope<'a>(
    report: &'a Value,
    correlation: Option<&CommandCorrelation>,
) -> Option<&'a Map<String, Value>> {
    let correlation = correlation?;
    report
        .get(&correlation.section)?
        .as_object()
        .filter(|command| {
            command.get("sequence_id").and_then(Value::as_str)
                == Some(correlation.sequence.as_str())
                && command.get("command").and_then(Value::as_str)
                    == Some(correlation.command.as_str())
        })
}

fn next_sequence_id() -> String {
    next_sequence().to_string()
}

/// Bambu firmware treats the sequence id as a signed 32-bit value.
const MAX_SAFE_SEQUENCE: u64 = i32::MAX as u64;

fn wrap_sequence(previous: u64) -> u64 {
    if previous >= MAX_SAFE_SEQUENCE {
        1
    } else {
        previous + 1
    }
}

fn next_sequence() -> u64 {
    SEQUENCE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |previous| {
            Some(wrap_sequence(previous))
        })
        .map_or(1, wrap_sequence)
}

fn device_action_payload(status: &Status, action: DeviceAction) -> Result<String, Error> {
    let extension = status.extensions.bambu_lan.as_ref();
    let extruders = extension
        .and_then(|extension| extension.extruder_count)
        .unwrap_or(1);
    let command = |mut fields: Value| {
        fields["sequence_id"] = next_sequence_id().into();
        json!({ "print": fields }).to_string()
    };
    let rack = || {
        extension
            .and_then(|extension| extension.hotend_rack.as_ref())
            .ok_or(Error::Unsupported("a hotend rack on this printer"))
    };
    Ok(match action {
        DeviceAction::SelectExtruder { extruder } => {
            if extruder >= extruders {
                return Err(Error::Unsupported("requested extruder on this printer"));
            }
            command(json!({ "command": "select_extruder", "extruder_index": extruder }))
        }
        DeviceAction::Extrude {
            extruder,
            millimeters,
        } => {
            if extruder >= extruders || millimeters == 0 || millimeters.abs() > 10 {
                return Err(Error::InvalidMotion);
            }
            let key = match (extruders, extruder) {
                (1, _) => "nozzle",
                (_, 0) => "nozzleRight",
                _ => "nozzleLeft",
            };
            let hot = status
                .controls
                .temperatures
                .get(key)
                .and_then(|control| control.current_celsius)
                .is_some_and(|celsius| celsius >= EXTRUSION_MINIMUM_CELSIUS);
            if !hot {
                return Err(Error::InvalidMotion);
            }
            if extension.is_some_and(|extension| extension.extrusion_command) {
                command(json!({
                    "command": "set_extrusion_length",
                    "extruder_index": extruder,
                    "length": millimeters,
                }))
            } else {
                gcode_payload(&format!("M83\nG0 E{millimeters}.0 F900"))
            }
        }
        DeviceAction::Airduct { mode, submode } => {
            let known = extension
                .and_then(|extension| extension.airduct.as_ref())
                .is_some_and(|airduct| airduct.modes.contains(&mode));
            if !known || !(-1..=1).contains(&submode) {
                return Err(Error::Unsupported(
                    "requested air-duct mode on this printer",
                ));
            }
            command(json!({ "command": "set_airduct", "modeId": mode, "submode": submode }))
        }
        DeviceAction::RackHome | DeviceAction::RackRowA | DeviceAction::RackRowB => {
            rack()?;
            let target = match action {
                DeviceAction::RackRowA => 1,
                DeviceAction::RackRowB => 2,
                _ => 0,
            };
            command(json!({ "command": "nozzle_holder_ctrl", "action": target }))
        }
        DeviceAction::RackRead => {
            if rack()?.busy {
                return Err(Error::CommandRejected);
            }
            command(json!({ "command": "holder_nozzle_refresh", "id": 255 }))
        }
    })
}

fn gcode_payload(gcode: &str) -> String {
    json!({
        "print": {
            "sequence_id": next_sequence_id(),
            "command": "gcode_line",
            "param": gcode.trim_end_matches(['\r', '\n']),
        }
    })
    .to_string()
}

fn ledctrl_payload(node: &str, state: LightState) -> String {
    json!({
        "system": {
            "sequence_id": next_sequence_id(),
            "command": "ledctrl",
            "led_node": node,
            "led_mode": match state {
                LightState::On => "on",
                LightState::Off => "off",
            },
            "led_on_time": 500,
            "led_off_time": 500,
            "loop_times": 1,
            "interval_time": 1000,
        }
    })
    .to_string()
}

fn modern_fan_index(fan: &str) -> Option<u8> {
    match fan {
        "hotend" => Some(0),
        "parts" => Some(1),
        "auxiliary" => Some(2),
        "exhaust" => Some(3),
        "hotendSecondary" => Some(4),
        "mainboard" => Some(5),
        "heat" => Some(6),
        "auxiliarySecondary" => Some(10),
        _ => fan.strip_prefix("fan")?.parse().ok(),
    }
}

fn set_fan_payload(index: u8, speed_percent: u8) -> String {
    json!({
        "print": {
            "sequence_id": next_sequence_id(),
            "command": "set_fan",
            "fan_index": index,
            // A whole percentage, as Bambu Studio sends it (0-100).
            "speed": speed_percent,
        }
    })
    .to_string()
}

/// Wraps a relative move in Bambu Studio's manual-move guards: save the
/// soft-endstop state, enable the endstops on every axis, save the reference
/// mode, move, then restore both. The guard lines are Studio's own text,
/// trailing spaces included.
fn jog_gcode(movement: &str) -> String {
    format!(
        "M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 {movement}\nM1002 pop_ref_mode\nM211 R"
    )
}

/// Chooses the command for the fan protocol this firmware actually reports.
/// `auxiliary` exists in both key spaces, so the observed generation — never
/// the key name — decides whether `set_fan` or legacy `M106` g-code is sent.
fn fan_command_payload(airduct: bool, fan: &str, speed_percent: u8) -> Result<String, Error> {
    if airduct {
        let index = modern_fan_index(fan).ok_or(Error::Unsupported("requested fan"))?;
        return Ok(set_fan_payload(index, speed_percent));
    }
    let prefix = match fan {
        "partCooling" => "M106",
        "auxiliary" => "M106 P2",
        "chamber" => "M106 P3",
        _ => return Err(Error::Unsupported("requested fan")),
    };
    let pwm = (u16::from(speed_percent) * 255 + 50) / 100;
    Ok(gcode_payload(&format!("{prefix} S{pwm}")))
}

fn nozzle_index(item: &str) -> Option<u8> {
    match item {
        "nozzleRight" => Some(0),
        "nozzleLeft" => Some(1),
        _ => item.strip_prefix("nozzle")?.parse().ok(),
    }
}

fn set_nozzle_temperature_payload(extruder_index: u8, target_celsius: f64) -> String {
    json!({
        "print": {
            "sequence_id": next_sequence_id(),
            "command": "set_nozzle_temp",
            "extruder_index": extruder_index,
            "target_temp": target_celsius as i64,
        }
    })
    .to_string()
}

fn validate_temperature_control(
    status: &Status,
    item: &str,
    target_celsius: f64,
) -> Result<(), Error> {
    let control = status
        .controls
        .temperatures
        .get(item)
        .ok_or(Error::Unsupported(
            "requested temperature on this printer model",
        ))?;
    if !control.controllable {
        return Err(Error::Unsupported(
            "requested temperature is telemetry only",
        ));
    }
    // The printer's own range, reported or seeded for the exact model, is the
    // limit whether it is tighter or wider than the fixed caps. Those only
    // stand in for a bound the printer does not give.
    let minimum = control.minimum_celsius.unwrap_or(0.0);
    let maximum = control.maximum_celsius.unwrap_or(match control.kind {
        TemperatureKind::Nozzle => 300.0,
        TemperatureKind::Bed | TemperatureKind::Chamber => 120.0,
    });
    // Zero switches the heater off, so no range may refuse it. Bambu Studio
    // exempts zero from the same minimum.
    if target_celsius != 0.0 && !(minimum..=maximum).contains(&target_celsius) {
        return Err(Error::InvalidTemperatureTarget);
    }
    Ok(())
}

fn job_start_payload(
    storage: &str,
    path: &str,
    tunnel_storage: bool,
    options: JobStartOptions,
) -> Result<String, Error> {
    let filename = path
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .ok_or(Error::InvalidDevicePath)?;
    let extension = filename.rsplit('.').next().unwrap_or_default();
    let command = if extension.eq_ignore_ascii_case("3mf") {
        "project_file"
    } else if extension.eq_ignore_ascii_case("gcode") {
        "gcode_file"
    } else {
        return Err(Error::InvalidDevicePath);
    };
    let mut print = Map::new();
    print.insert("sequence_id".into(), Value::String(next_sequence_id()));
    print.insert("command".into(), Value::String(command.into()));
    print.insert(
        "bed_type".into(),
        Value::String(options.bed_type.clone().unwrap_or_else(|| "auto".into())),
    );
    print.insert("bed_leveling".into(), Value::Bool(!options.skip_leveling));
    print.insert("flow_cali".into(), Value::Bool(options.flow_calibration));
    print.insert(
        "vibration_cali".into(),
        Value::Bool(options.vibration_calibration),
    );
    print.insert(
        "layer_inspect".into(),
        Value::Bool(options.layer_inspection),
    );
    print.insert("timelapse".into(), Value::Bool(options.timelapse));
    print.insert("use_ams".into(), Value::Bool(options.use_ams));
    if command == "project_file" {
        let plate = options.plate.unwrap_or(1).max(1);
        print.insert(
            "param".into(),
            Value::String(format!("Metadata/plate_{plate}.gcode")),
        );
        print.insert(
            "subtask_name".into(),
            Value::String(
                options
                    .display_name
                    .clone()
                    .unwrap_or_else(|| filename.into()),
            ),
        );
        for key in ["project_id", "profile_id", "task_id", "subtask_id", "cfg"] {
            print.insert(key.into(), Value::String("0".into()));
        }
        print.insert(
            "file".into(),
            Value::String(path.trim_start_matches('/').into()),
        );
        print.insert(
            "url".into(),
            Value::String(job_file_url(storage, path, tunnel_storage)),
        );
        print.insert("md5".into(), Value::String(String::new()));
        print.insert("ams_mapping".into(), json!(options.ams_mapping));
        print.insert(
            "ams_mapping2".into(),
            options
                .ams_mapping2
                .iter()
                .map(|slot| json!({"ams_id": slot.ams_id, "slot_id": slot.slot_id}))
                .collect(),
        );
        if !options.nozzle_mapping.is_empty() {
            print.insert("nozzle_mapping".into(), json!(options.nozzle_mapping));
        }
        // Each calibration boolean above is paired with an integer that
        // newer printers decide from: 1 runs the calibration and 0 skips it.
        print.insert(
            "auto_bed_leveling".into(),
            Value::from(u8::from(!options.skip_leveling)),
        );
        print.insert(
            "nozzle_offset_cali".into(),
            Value::from(u8::from(options.nozzle_offset_calibration)),
        );
        print.insert(
            "extrude_cali_flag".into(),
            Value::from(u8::from(options.flow_calibration)),
        );
    } else {
        print.insert("param".into(), Value::String(path.into()));
        print.insert(
            "subtask_name".into(),
            Value::String(
                options
                    .display_name
                    .clone()
                    .unwrap_or_else(|| filename.into()),
            ),
        );
        print.insert("plate_idx".into(), Value::from(options.plate.unwrap_or(0)));
    }
    Ok(Value::Object(Map::from_iter([("print".into(), Value::Object(print))])).to_string())
}

fn validate_job_options(profile: &Profile, options: &JobStartOptions) -> Result<(), Error> {
    if options.plate == Some(0)
        || options.display_name.as_ref().is_some_and(|value| {
            value.is_empty() || value.len() > 99 || value.chars().any(char::is_control)
        })
        || options.bed_type.as_ref().is_some_and(|value| {
            value.is_empty() || value.len() > 64 || value.chars().any(char::is_control)
        })
        // Spool holders (254 and 255) are named only in `ams_mapping2`, and a
        // print fed from them alone keeps `use_ams` off.
        || (!options.use_ams
            && (options.ams_mapping.iter().any(|tray| *tray >= 0)
                || options.ams_mapping2.iter().any(|slot| slot.ams_id < 254)))
        || options.ams_mapping.len() > MAX_PROJECT_FILAMENTS as usize
        || options.ams_mapping.iter().any(|tray| !(-1..254).contains(tray))
        || options.nozzle_mapping.len() > MAX_PROJECT_FILAMENTS as usize
        || options
            .nozzle_mapping
            .iter()
            .any(|nozzle| !(-1..=255).contains(nozzle))
        || (!options.ams_mapping2.is_empty()
            && options.ams_mapping2.len() != options.ams_mapping.len())
    {
        return Err(Error::Unsupported("requested print options"));
    }
    if !options.nozzle_mapping.is_empty()
        && profile.default_capabilities().extruder_count == Some(1)
    {
        return Err(Error::Unsupported(
            "nozzle mapping on a single-extruder model",
        ));
    }
    Ok(())
}

/// A single-extruder printer reports its spool holder as tray 254 but is
/// addressed as 255, the id Bambu Studio gives a legacy `vt_tray`.
fn address_spool_holder(profile: &Profile, options: &mut JobStartOptions) {
    if profile.default_capabilities().extruder_count == Some(1) {
        for slot in &mut options.ams_mapping2 {
            if slot.ams_id == 254 {
                slot.ams_id = 255;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StatusReportKind {
    Full,
    Delta,
}

fn status_report_kind(report: &Value) -> Option<StatusReportKind> {
    let print = report.get("print")?.as_object()?;
    if let Some(command) = string(print.get("command"))
        && command != "push_status"
    {
        return None;
    }
    match integer(print.get("msg")) {
        Some(0) => Some(StatusReportKind::Full),
        Some(1) => Some(StatusReportKind::Delta),
        Some(_) => None,
        None if print.contains_key("gcode_state") => Some(StatusReportKind::Full),
        None if string(print.get("command")).as_deref() == Some("push_status") => {
            Some(StatusReportKind::Full)
        }
        None => None,
    }
}

fn is_full_report(report: &Value) -> bool {
    status_report_kind(report) == Some(StatusReportKind::Full)
}

fn version_info(report: &Value) -> Option<Value> {
    let info = report.get("info")?.as_object()?;
    if string(info.get("command")).as_deref() != Some("get_version")
        || string(info.get("result")).as_deref() == Some("fail")
        || info.get("module").and_then(Value::as_array)?.is_empty()
    {
        return None;
    }
    Some(Value::Object(info.clone()))
}

fn refine_runtime_capabilities(
    mut capabilities: RuntimeCapabilities,
    serial: &str,
    configured_model: &str,
    status: Option<&Value>,
    info: Option<&Value>,
) -> RuntimeCapabilities {
    // Identity is resolved first so the model-derived defaults are rebuilt
    // before any observation merges on top of them. The configured model is
    // only the lowest-trust candidate: a profile added without `--model`
    // would otherwise route an H2D as an unknown printer forever.
    //
    // It is read from the profile rather than from `capabilities.identity`,
    // because this runs again on every status report and the identity already
    // holds the *detected* model by then -- re-reading it there would erase a
    // conflict against a stale configured model after the first refine.
    let firmware = info.map(FirmwareInventory::from_version_info);
    let detection = super::detect(
        serial,
        configured_model,
        firmware.as_ref().unwrap_or(&capabilities.firmware),
    );
    if detection.identity != capabilities.identity {
        let observations = std::mem::take(&mut capabilities.observations);
        capabilities = RuntimeCapabilities::for_identity(detection.identity);
        capabilities.observations = observations;
    }
    capabilities.model_source = detection.source;
    capabilities.model_conflicts = detection.conflicts;
    if let Some(firmware) = firmware {
        capabilities.firmware = firmware;
    }
    if let Some(status) = status {
        capabilities
            .observations
            .merge_status(status, is_full_report(status));
        capabilities.authorization_resolution = resolve_authorization(status);
        capabilities.authorization = capabilities.authorization_resolution.effective;
    }
    let empty = Map::new();
    let print = capabilities.effective_print(
        status
            .and_then(|status| status.get("print"))
            .and_then(Value::as_object)
            .unwrap_or(&empty),
    );
    if !print.is_empty() {
        let print = &print;
        capabilities.extruder_count =
            observed_extruder_count(print).or(capabilities.extruder_count);
        if print.contains_key("ams") {
            capabilities.ams_supported = Some(true);
        }
        capabilities.mqtt_alive_supported = print
            .get("support_mqtt_alive")
            .and_then(Value::as_bool)
            .or(capabilities.mqtt_alive_supported);
        capabilities.send_to_storage_supported = observed_bool(
            print,
            "support_send_to_sd",
            capabilities.send_to_storage_supported,
        );
        capabilities.flow_calibration_supported = observed_bool(
            print,
            "support_flow_calibration",
            capabilities.flow_calibration_supported,
        );
        capabilities.timelapse_supported =
            observed_bool(print, "support_timelapse", capabilities.timelapse_supported);
        capabilities.ams_humidity_supported = observed_bool(
            print,
            "support_ams_humidity",
            capabilities.ams_humidity_supported,
        );
        capabilities.bed_leveling = match integer(print.get("support_bed_leveling")) {
            Some(0) => BedLevelingSupport::Unsupported,
            Some(1) => BedLevelingSupport::Toggle,
            Some(2) => BedLevelingSupport::AutomaticOrToggle,
            _ => capabilities.bed_leveling,
        };
        capabilities.nozzle_temperature_range = observed_range(
            print.get("nozzle_temp_range"),
            capabilities.nozzle_temperature_range,
        );
        capabilities.bed_temperature_range = observed_range(
            print.get("bed_temp_range"),
            capabilities.bed_temperature_range,
        );
        if has_emmc(print) == Some(true) {
            capabilities.storage_transport = StorageTransport::Tunnel6000;
            if !capabilities.storage_volumes.contains(&StorageVolume::Emmc) {
                capabilities.storage_volumes.push(StorageVolume::Emmc);
            }
        }
        capabilities.firmware_version = firmware_version(print).or(capabilities.firmware_version);
    }
    // The `ota` module's own version outranks anything the status report
    // inferred, so it is applied after the status merge, as before.
    if info.is_some()
        && let Some(version) = capabilities.firmware.software("ota")
    {
        capabilities.firmware_version = Some(version.raw.clone());
    }
    capabilities
}

fn observed_bool(print: &Map<String, Value>, field: &str, fallback: Option<bool>) -> Option<bool> {
    print.get(field).and_then(Value::as_bool).or(fallback)
}

fn observed_range(value: Option<&Value>, fallback: Option<[i32; 2]>) -> Option<[i32; 2]> {
    let values = value?.as_array()?;
    if values.len() != 2 {
        return fallback;
    }
    let minimum = integer(values.first()).and_then(|value| value.try_into().ok());
    let maximum = integer(values.get(1)).and_then(|value| value.try_into().ok());
    match (minimum, maximum) {
        (Some(minimum), Some(maximum)) if minimum <= maximum => Some([minimum, maximum]),
        _ => fallback,
    }
}

// AMS 3H/3P deltas can carry just one rack tray. Keep the unit's type and
// untouched slots, replacing a reported tray in full so removal drops old
// material. Never carry this inventory across a full report or an empty list.
fn merge_rack_delta(base: &mut Value, delta: &Value) -> bool {
    let (Some(units), Some(changes)) = (base.as_array(), delta.as_array()) else {
        return false;
    };
    if changes.is_empty()
        || changes.len() > units.len()
        || units.len() > 256
        || !units
            .iter()
            .any(|unit| matches!(ams_type(unit), Some(6 | 7)))
    {
        return false;
    }
    let mut merged = units.clone();
    for change in changes {
        let Some(id) = integer(change.get("id")) else {
            return false;
        };
        let Some(unit) = merged.iter_mut().find(|u| integer(u.get("id")) == Some(id)) else {
            return false;
        };
        if !matches!(ams_type(unit), Some(6 | 7))
            || (change.get("info").is_some() && ams_type(change) != ams_type(unit))
        {
            return false;
        }
        let mut patch = change.clone();
        if let (Some(old), Some(new)) = (
            unit.get("tray").and_then(Value::as_array),
            change.get("tray").and_then(Value::as_array),
        ) && !new.is_empty()
            && old.len() <= 9
            && new.len() < old.len()
        {
            let mut trays = old.clone();
            for tray in new {
                let Some(slot) = integer(tray.get("id")) else {
                    return false;
                };
                let Some(previous) = trays
                    .iter_mut()
                    .find(|t| integer(t.get("id")) == Some(slot))
                else {
                    return false;
                };
                *previous = tray.clone();
            }
            patch["tray"] = Value::Array(trays);
        }
        merge_status_delta(unit, &patch);
    }
    *base = Value::Array(merged);
    true
}

/// Mirrors Bambu Studio's `json_diff::diff2all`: omitted object keys retain
/// their baseline values, nested objects merge recursively, and present
/// scalars/arrays/nulls replace the previous value except for rack AMS deltas.
fn merge_status_delta(base: &mut Value, delta: &Value) {
    let (Some(base), Some(delta)) = (base.as_object_mut(), delta.as_object()) else {
        *base = delta.clone();
        return;
    };
    for (key, value) in delta {
        if key == "ams"
            && let Some(previous) = base.get_mut(key)
            && merge_rack_delta(previous, value)
        {
            continue;
        }
        match base.get_mut(key) {
            Some(previous) if previous.is_object() && value.is_object() => {
                merge_status_delta(previous, value);
            }
            _ => {
                base.insert(key.clone(), value.clone());
            }
        }
    }
}

fn reported_job_state(report: &Value) -> Option<&str> {
    let print = report.get("print")?;
    print
        .get("job")
        .and_then(|job| job.get("job_state"))
        .and_then(Value::as_str)
        .or_else(|| print.get("gcode_state").and_then(Value::as_str))
}

// Preparation is busy for controls, but firmware can still refuse the file.
fn print_started(report: &Value) -> bool {
    status_report_kind(report).is_some()
        && matches!(reported_job_state(report), Some("PRINTING" | "RUNNING"))
}

fn object_skipped(report: &Value, id: u32) -> bool {
    status_report_kind(report).is_some()
        && report
            .pointer("/print/s_obj")
            .and_then(Value::as_array)
            .is_some_and(|ids| {
                ids.iter()
                    .any(|value| integer(Some(value)) == Some(i64::from(id)))
            })
}

fn report_state_is(report: &Value, states: &[PrinterState]) -> bool {
    parse_status_value(report)
        .map(|status| states.contains(&status.state))
        .unwrap_or(false)
}

/// Confirms a fan reached the requested speed using the same control map the
/// command was dispatched from. `Status::fans` only ever carries the four
/// legacy slot names, so an airduct key looked up there is never found and the
/// exchange would spin until it timed out on a command the printer accepted.
fn fan_speed_matches(
    report: &Value,
    fan: &str,
    speed_percent: u8,
    capabilities: &RuntimeCapabilities,
) -> bool {
    parse_status_value_with_capabilities(report, capabilities)
        .ok()
        .and_then(|status| {
            status
                .controls
                .fans
                .get(fan)
                .and_then(|control| control.speed_percent)
        })
        // Legacy reports use a 0-15 scale, so one step is about 7 points.
        .is_some_and(|reported| reported.abs_diff(speed_percent) <= 7)
}

fn light_state_is(report: &Value, light: &str, state: LightState) -> bool {
    lights_report(report).is_some_and(|lights| {
        lights.iter().any(|entry| {
            entry.get("node").and_then(Value::as_str) == Some(light)
                && entry.get("mode").and_then(Value::as_str)
                    == Some(match state {
                        LightState::On => "on",
                        LightState::Off => "off",
                    })
        })
    })
}

fn light_unsupported_on_model(report: &Value, light: &str) -> bool {
    is_full_report(report)
        && lights_report(report).is_some_and(|lights| {
            !lights.is_empty()
                && !lights
                    .iter()
                    .any(|entry| entry.get("node").and_then(Value::as_str) == Some(light))
        })
}

fn lights_report(report: &Value) -> Option<&Vec<Value>> {
    report
        .get("lights_report")
        .or_else(|| {
            report
                .get("print")
                .and_then(|print| print.get("lights_report"))
        })
        .and_then(Value::as_array)
}

#[cfg(test)]
fn parse_status(report: &[u8]) -> Result<Status, Error> {
    let value = serde_json::from_slice(report).map_err(|_| Error::InvalidResponse)?;
    parse_status_value(&value)
}

fn parse_status_value(report: &Value) -> Result<Status, Error> {
    parse_status_value_with_capabilities(report, &RuntimeCapabilities::default())
}

fn parse_status_value_with_capabilities(
    report: &Value,
    capabilities: &RuntimeCapabilities,
) -> Result<Status, Error> {
    let print = report
        .get("print")
        .and_then(Value::as_object)
        .ok_or(Error::InvalidResponse)?;
    let reported_state = reported_job_state(report);
    let model = capabilities.identity.canonical;
    let print_error = reported_print_error(print, reported_state == Some("FAILED"), model);
    let state = match reported_state {
        Some("IDLE" | "FINISH") => PrinterState::Idle,
        Some("PRINTING" | "PREPARE" | "RUNNING" | "SLICING") => PrinterState::Printing,
        // Firmware reports PAUSE; PAUSED is accepted for third-party stacks.
        Some("PAUSE" | "PAUSED") => PrinterState::Paused,
        // A job that did not complete rests in FAILED until the next one
        // starts, whether it failed or was stopped. It is a fault only while
        // the printer still reports an error for it.
        Some("FAILED") if print_error.is_some() => PrinterState::Error,
        Some("FAILED") => PrinterState::Idle,
        Some(_) => PrinterState::Unknown,
        None => return Err(Error::InvalidResponse),
    };
    let nozzle = mounted_tool_temperature(print, model)
        .or_else(|| active_nozzle_temperature(print))
        .or_else(|| heater(print, "nozzle_temper", "nozzle_target_temper"))
        .or_else(|| primary_nozzle_temperature(print));
    let bed = bed_temperature(print);
    let effective_print = capabilities.effective_print(print);
    let chamber = chamber_temperature(&effective_print);
    let temperatures =
        (nozzle.is_some() || bed.is_some() || chamber.is_some()).then_some(Temperatures {
            nozzle,
            bed,
            chamber,
        });
    let mut warnings = Vec::new();
    if temperatures.is_none() {
        warnings.push(StatusWarning {
            code: "temperature_data_unavailable",
            message: "temperature data unavailable",
        });
    }
    let progress = integer(print.get("mc_percent"))
        .or_else(|| integer(print.get("percent")))
        .map(|percent| Progress {
            percent: percent.clamp(0, 100).try_into().unwrap_or_default(),
            preparation_percent: integer(print.get("gcode_file_prepare_percent"))
                .or_else(|| integer(print.get("prepare_per")))
                .map(|value| value.clamp(0, 100).try_into().unwrap_or_default()),
            current_layer: integer(print.get("layer_num"))
                .or_else(|| integer(print.get("mc_layer_num")))
                .and_then(|value| value.try_into().ok()),
            total_layers: integer(print.get("total_layer_num"))
                .and_then(|value| value.try_into().ok()),
        });
    if progress.is_none() {
        warnings.push(StatusWarning {
            code: "progress_unavailable",
            message: "progress unavailable",
        });
    }
    let job_name = string(print.get("subtask_name"))
        .filter(|value| !value.is_empty())
        .or_else(|| string(print.get("gcode_file")).filter(|value| !value.is_empty()));
    let job = job_name.map(|name| Job {
        id: synthetic_job_id(print, &name),
        name,
    });
    let hms = super::hms::events(print, model);
    let errors = status_errors(print, state, print_error, &hms);
    let fans = status_fans(print);
    let lights = lights(report);
    let (controls, airduct_fans) =
        control_inventory(&effective_print, &temperatures, &fans, &lights);
    let extension = BambuExtension {
        // Filled in by the caller, which holds the detected identity; the
        // status report alone never names the model.
        detected_model: None,
        ams: ams_data(print),
        sd_card_state: sd_card_state(print),
        emmc_storage: has_emmc(print),
        extruder_count: observed_extruder_count(print),
        mqtt_alive_supported: print.get("support_mqtt_alive").and_then(Value::as_bool),
        status_transport: report
            .get("_melt")
            .and_then(|metadata| metadata.get("status_transport"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        reported_ip: reported_ip(print),
        hms,
        airduct_fans,
        active_extruder: print
            .get("device")
            .and_then(|device| device.get("extruder"))
            .and_then(active_extruder_id),
        airduct: airduct(print, model),
        hotend_rack: hotend_rack(print),
        extrusion_command: ["cfg", "fun", "aux", "stat"]
            .iter()
            .all(|key| print.contains_key(*key)),
    };
    Ok(Status {
        state,
        job_completed: reported_state == Some("FINISH"),
        temperatures,
        job,
        progress,
        errors,
        warnings,
        fans,
        time_estimates: time_estimates(print),
        speed_level: speed_level(print),
        wifi: wifi(print),
        lights,
        controls,
        print_meta: print_meta(print),
        stage: stage(print, state),
        stage_code: stage_code(print),
        timelapse: timelapse(print),
        gcode_position: gcode_position(print),
        firmware_version: firmware_version(print),
        extensions: Extensions {
            bambu_lan: (!extension.is_empty()).then_some(extension),
        },
    })
}

/// Studio's count: `state` bits 0-3, never above two, and one on a
/// nozzle-rack printer, whose firmware over-reports it. `info` may list more
/// entries than that, so its length decides nothing.
fn observed_extruder_count(print: &Map<String, Value>) -> Option<u8> {
    let state = integer(print.get("device")?.get("extruder")?.get("state"))?;
    let state = u32::try_from(state).ok()?;
    // ponytail: counts the external inputs in this report, where Studio
    // counts every distinct one it has seen since connecting.
    let rack = print
        .get("vir_slot")
        .and_then(Value::as_array)
        .is_some_and(|inputs| inputs.len() > 2);
    let count = if rack { 1 } else { (state & 0xf).min(2) };
    u8::try_from(count).ok().filter(|count| *count > 0)
}

/// Bambu Studio reads `fun` as a hexadecimal feature bitmap.
fn feature_bit(print: &Map<String, Value>, bit: u32) -> bool {
    let fun = print.get("fun");
    fun.and_then(Value::as_str)
        .and_then(|text| u64::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok())
        .or_else(|| fun.and_then(Value::as_u64))
        .is_some_and(|flags| flags >> bit & 1 == 1)
}

fn airduct(print: &Map<String, Value>, model: CanonicalModel) -> Option<Airduct> {
    let airduct = print.get("device")?.get("airduct")?;
    let mode = integer(airduct.get("modeCur"))?;
    // Studio lists only the first two modes on H2-class printers and never
    // offers mode 2 (exhaust).
    let shown = if matches!(
        model,
        CanonicalModel::H2D | CanonicalModel::H2DPro | CanonicalModel::H2S | CanonicalModel::H2C
    ) {
        2
    } else {
        usize::MAX
    };
    let modes = airduct
        .get("modeList")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(shown)
        .filter_map(|entry| integer(entry.get("modeId")))
        .filter(|id| *id != 2)
        .collect();
    Some(Airduct {
        mode,
        modes,
        filter: (mode == 0 && feature_bit(print, 46))
            .then(|| integer(airduct.get("subMode")) == Some(1)),
    })
}

fn hotend_rack(print: &Map<String, Value>) -> Option<HotendRack> {
    let device = print.get("device")?;
    let holder = device.get("holder");
    if !feature_bit(print, 60) && holder.is_none() {
        return None;
    }
    let holder = holder.unwrap_or(&Value::Null);
    let nozzle = device.get("nozzle").unwrap_or(&Value::Null);
    let nozzle_state = integer(nozzle.get("state")).unwrap_or(0);
    let hotends = nozzle
        .get("info")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = u8::try_from(integer(entry.get("id"))?).ok()?;
            let (slot, extruder) = if id >> 4 == 1 {
                (Some(id & 0xf), None)
            } else {
                (None, Some(id & 0xf))
            };
            let kind = string(entry.get("type")).unwrap_or_default();
            let code = |range: std::ops::Range<usize>| kind.get(range).unwrap_or_default();
            Some(Hotend {
                slot,
                extruder,
                diameter_mm: number(entry.get("diameter")).filter(|value| *value > 0.0),
                flow: match code(1..2) {
                    "S" | "A" | "X" => Some("standard"),
                    "H" | "E" => Some("highFlow"),
                    "U" => Some("uFlow"),
                    "B" => Some("eFlow"),
                    _ => None,
                },
                material: match code(2..4) {
                    "00" => Some("stainlessSteel"),
                    "01" => Some("hardenedSteel"),
                    "05" => Some("tungstenCarbide"),
                    _ => match kind.as_str() {
                        "stainless_steel" => Some("stainlessSteel"),
                        "hardened_steel" => Some("hardenedSteel"),
                        "tungsten_carbide" => Some("tungstenCarbide"),
                        _ => None,
                    },
                },
                color: string(entry.get("color_m")).filter(|color| !color.is_empty()),
                print_seconds: integer(entry.get("p_t")).and_then(|value| value.try_into().ok()),
                state: match integer(entry.get("stat")).map(|stat| (stat >> 1) & 3) {
                    Some(1) => "error",
                    Some(2) => "unknown",
                    _ => "ok",
                },
            })
        })
        .collect();
    Some(HotendRack {
        position: match integer(holder.get("pos")) {
            Some(1) => "rowA",
            Some(2) => "rowB",
            Some(3) => "home",
            _ => "unknown",
        },
        busy: integer(holder.get("stat")).is_some_and(|stat| stat > 0),
        reading: nozzle_state & 0xf == 1 || (nozzle_state >> 4) & 0xf > 0,
        hotends,
    })
}

fn reported_ip(print: &Map<String, Value>) -> Option<String> {
    if let Some(address) = string(print.get("wifi_ip"))
        .and_then(|address| address.trim().parse::<Ipv4Addr>().ok())
        .filter(|address| usable_reported_ip(*address))
    {
        return Some(address.to_string());
    }

    print
        .get("net")?
        .get("info")?
        .as_array()?
        .iter()
        .filter_map(|interface| integer(interface.get("ip")))
        .filter_map(|value| u32::try_from(value).ok())
        .map(|value| Ipv4Addr::from(value.to_le_bytes()))
        .find(|address| usable_reported_ip(*address))
        .map(|address| address.to_string())
}

fn usable_reported_ip(address: Ipv4Addr) -> bool {
    !address.is_unspecified()
        && !address.is_loopback()
        && !address.is_multicast()
        && address != Ipv4Addr::BROADCAST
}

// After a P3C tool change the extruder can still describe the parked tool.
// Only trust a unique, mounted rack entry with a valid physical address.
fn mounted_tool_temperature(
    print: &Map<String, Value>,
    model: CanonicalModel,
) -> Option<Temperature> {
    let count = match model {
        CanonicalModel::P3C => 7,
        CanonicalModel::H3C => 9,
        _ => return None,
    };
    let tools = print
        .get("device")?
        .get("nozzle")?
        .get("info")?
        .as_array()?;
    let mut mounted = tools
        .iter()
        .filter(|tool| integer(tool.get("id")) == Some(0));
    let tool = mounted.next()?;
    if mounted.next().is_some() || !(0..count).contains(&integer(tool.get("addr_id"))?) {
        return None;
    }
    packed_temperature(integer(tool.get("temp"))?)
}

/// Dual-nozzle firmware keeps publishing the flat `nozzle_temper` pair, but it
/// does not follow the nozzle in use, so a report listing several extruders
/// reads the active `device.extruder.info` entry instead. Single-extruder
/// reports keep the flat pair, which also carries fractional readings.
fn active_nozzle_temperature(print: &Map<String, Value>) -> Option<Temperature> {
    let extruder = print.get("device")?.get("extruder")?;
    if extruder.get("info")?.as_array()?.len() < 2 {
        return None;
    }
    let entry = active_extruder(extruder)?;
    packed_temperature(integer(entry.get("temp"))?)
}

fn primary_nozzle_temperature(print: &Map<String, Value>) -> Option<Temperature> {
    let entries = print
        .get("device")?
        .get("extruder")?
        .get("info")?
        .as_array()?;
    let primary = entries
        .iter()
        .find(|entry| integer(entry.get("id")) == Some(0))
        .or_else(|| entries.first())?;
    packed_temperature(integer(primary.get("temp"))?)
}

fn bed_temperature(print: &Map<String, Value>) -> Option<Temperature> {
    heater(print, "bed_temper", "bed_target_temper").or_else(|| {
        let packed = integer(print.get("device")?.get("bed_temp"))?;
        packed_temperature(packed)
    })
}

/// Chamber readings move between firmware generations: X1-class printers report
/// a flat `chamber_temper`, while H2-class printers expose the chamber
/// temperature controller at `device.ctc.info.temp`.
///
/// Printers without a chamber sensor publish a fixed filler in
/// `chamber_temper`, so the reading is dropped where Bambu Studio's
/// `SupportChamberTempDisplay` hides it: `support_chamber_temp_display` when
/// stated, else `support_chamber`. Reports do not carry these keys; they come
/// from the model defaults, and a printer that states neither keeps its value.
// ponytail: two known layouts, not a recursive key search. Add another arm if a
// model reports the chamber somewhere else.
fn chamber_temperature(print: &Map<String, Value>) -> Option<Temperature> {
    let stated = |key| print.get(key).and_then(Value::as_bool);
    if stated("support_chamber_temp_display").or_else(|| stated("support_chamber")) == Some(false) {
        return None;
    }
    if let Some(current_celsius) = number(print.get("chamber_temper")) {
        return Some(Temperature {
            current_celsius,
            target_celsius: number(print.get("ctt")),
        });
    }
    let packed = integer(print.get("device")?.get("ctc")?.get("info")?.get("temp"))?;
    packed_temperature(packed)
}

fn packed_temperature(value: i64) -> Option<Temperature> {
    let value: u32 = value.try_into().ok()?;
    Some(Temperature {
        current_celsius: f64::from(value & 0xffff),
        target_celsius: Some(f64::from(value >> 16)),
    })
}

fn heater(print: &Map<String, Value>, current: &str, target: &str) -> Option<Temperature> {
    let current_celsius = number(print.get(current));
    let target_celsius = number(print.get(target));
    (current_celsius.is_some() || target_celsius.is_some()).then_some(Temperature {
        current_celsius: current_celsius.unwrap_or_default(),
        target_celsius,
    })
}

fn status_errors(
    print: &Map<String, Value>,
    state: PrinterState,
    print_error: Option<(String, super::error_catalogue::Description)>,
    hms: &[crate::moonraker::HmsEvent],
) -> Vec<StatusError> {
    let mut errors = Vec::new();
    if let Some((raw_code, description)) = print_error {
        errors.push(StatusError {
            code: "printer_error",
            message: description
                .message
                .unwrap_or("printer reported an error")
                .into(),
            translations: description.translations,
            guide_url: description.guide_url,
            raw_code: Some(raw_code),
            image_id: print
                .get("err2")
                .and_then(|error| string(error.get("img_id")))
                .filter(|value| !value.is_empty()),
            recoverable: None,
        });
    }
    for event in hms.iter().filter(|event| event.alert) {
        errors.push(StatusError {
            code: event.code,
            message: event.message.clone(),
            translations: event.translations.clone(),
            guide_url: event.guide_url.clone(),
            raw_code: Some(event.raw_code.clone()),
            image_id: None,
            recoverable: None,
        });
    }
    // Every error state this parser produces now carries its print error.
    // Kept so that an error state can never be shown without an explanation.
    if errors.is_empty() && state == PrinterState::Error {
        errors.push(StatusError {
            code: "printer_error",
            message: "printer reported an error state".into(),
            translations: BTreeMap::new(),
            guide_url: None,
            raw_code: None,
            image_id: None,
            recoverable: None,
        });
    }
    errors
}

/// The active print error. `print_error` is the field Bambu Studio shows;
/// firmware that also publishes `mc_print_error_code` keeps it at `"0"`, so a
/// zero in either field means "none here", not "no error".
fn print_error_code(print: &Map<String, Value>) -> Option<i64> {
    ["print_error", "mc_print_error_code"]
        .into_iter()
        .filter_map(|field| integer(print.get(field)))
        .find(|code| *code != 0)
}

/// "The task was canceled." and "Printing was cancelled.": how a job ended at
/// the user's request, not a printer fault.
const USER_CANCEL_CODES: [i64; 2] = [0x0300_400C, 0x0500_400E];

/// The print error worth showing, with its catalogue description. A
/// user-cancel code says how the job ended and a code the catalogue lists with
/// blank text is vendor-internal, so neither is a fault. A job at rest in
/// `FAILED` keeps its reason in `fail_reason` after `print_error` returns to
/// zero; a running job is not judged by a reason left from an earlier one.
fn reported_print_error(
    print: &Map<String, Value>,
    failed: bool,
    model: super::CanonicalModel,
) -> Option<(String, super::error_catalogue::Description)> {
    let code = print_error_code(print)
        .or_else(|| integer(print.get("fail_reason")).filter(|code| failed && *code != 0))?;
    if USER_CANCEL_CODES.contains(&code) {
        return None;
    }
    let raw_code = format!("{code:08X}");
    let description =
        super::error_catalogue::describe(super::error_catalogue::Kind::Print, &raw_code, model);
    (!description.internal).then_some((raw_code, description))
}

fn status_fans(print: &Map<String, Value>) -> BTreeMap<String, u8> {
    [
        ("cooling_fan_speed", "partCooling"),
        ("heatbreak_fan_speed", "heatbreak"),
        ("big_fan1_speed", "auxiliary"),
        ("big_fan2_speed", "chamber"),
    ]
    .into_iter()
    .filter_map(|(field, name)| {
        integer(print.get(field)).map(|value| {
            let percent = (value.clamp(0, 15) * 100 + 7) / 15;
            (name.to_owned(), percent.try_into().unwrap_or(100))
        })
    })
    .collect()
}

/// Builds the control inventory and reports which fan protocol produced it.
/// The flag matters because `auxiliary` is a valid key in both generations.
fn control_inventory(
    print: &Map<String, Value>,
    temperatures: &Option<Temperatures>,
    fans: &BTreeMap<String, u8>,
    lights: &BTreeMap<String, String>,
) -> (ControlInventory, bool) {
    let airduct = airduct_fan_controls(print);
    let airduct_fans = airduct.is_some();
    (
        ControlInventory {
            temperatures: temperature_controls(print, temperatures),
            fans: airduct.unwrap_or_else(|| legacy_fan_controls(print, fans)),
            lights: light_controls(lights),
        },
        airduct_fans,
    )
}

fn temperature_controls(
    print: &Map<String, Value>,
    temperatures: &Option<Temperatures>,
) -> BTreeMap<String, TemperatureControl> {
    let mut controls = BTreeMap::new();
    let ranges = |key| numeric_range(print.get(key));
    let nozzle_range = ranges("nozzle_temp_range");
    let bed_range = ranges("bed_temp_range");
    let chamber_range = numeric_range(print.get("support_chamber_temp_edit_range"));

    let dual_nozzles = print
        .get("device")
        .and_then(|device| device.get("extruder"))
        .and_then(|extruder| extruder.get("info"))
        .and_then(Value::as_array)
        .filter(|entries| entries.len() > 1);
    if let Some(entries) = dual_nozzles {
        for entry in entries {
            let Some(id) = integer(entry.get("id")) else {
                continue;
            };
            let Some(temperature) = integer(entry.get("temp")).and_then(packed_temperature) else {
                continue;
            };
            let (key, position) = if id == 0 {
                ("nozzleRight".to_owned(), Some(ToolPosition::Right))
            } else if id == 1 {
                ("nozzleLeft".to_owned(), Some(ToolPosition::Left))
            } else {
                (format!("nozzle{id}"), None)
            };
            controls.insert(
                key,
                temperature_control(
                    TemperatureKind::Nozzle,
                    position,
                    &temperature,
                    nozzle_range,
                    true,
                ),
            );
        }
    } else if let Some(temperature) = temperatures
        .as_ref()
        .and_then(|temperatures| temperatures.nozzle.as_ref())
    {
        controls.insert(
            "nozzle".to_owned(),
            temperature_control(
                TemperatureKind::Nozzle,
                None,
                temperature,
                nozzle_range,
                true,
            ),
        );
    }
    if let Some(temperature) = temperatures
        .as_ref()
        .and_then(|temperatures| temperatures.bed.as_ref())
    {
        controls.insert(
            "bed".to_owned(),
            temperature_control(TemperatureKind::Bed, None, temperature, bed_range, true),
        );
    }
    if let Some(temperature) = temperatures
        .as_ref()
        .and_then(|temperatures| temperatures.chamber.as_ref())
    {
        // H2-class reports expose a dedicated chamber-temperature controller
        // under `device.ctc`, but do not consistently publish the legacy
        // `support_chamber_temp_edit` capability flag. An explicit flag still
        // wins; otherwise the controller node is the observed control path.
        let chamber_controllable = print
            .get("support_chamber_temp_edit")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| {
                print
                    .get("device")
                    .and_then(|device| device.get("ctc"))
                    .is_some()
            });
        controls.insert(
            "chamber".to_owned(),
            temperature_control(
                TemperatureKind::Chamber,
                None,
                temperature,
                chamber_range,
                chamber_controllable,
            ),
        );
    }
    controls
}

fn temperature_control(
    kind: TemperatureKind,
    position: Option<ToolPosition>,
    temperature: &Temperature,
    range: Option<(f64, f64)>,
    controllable: bool,
) -> TemperatureControl {
    TemperatureControl {
        kind,
        position,
        current_celsius: Some(temperature.current_celsius),
        target_celsius: temperature.target_celsius,
        minimum_celsius: range.map(|range| range.0),
        maximum_celsius: range.map(|range| range.1),
        controllable,
    }
}

fn numeric_range(value: Option<&Value>) -> Option<(f64, f64)> {
    let values = value?.as_array()?;
    Some((number(values.first())?, number(values.get(1))?))
}

fn legacy_fan_controls(
    print: &Map<String, Value>,
    fans: &BTreeMap<String, u8>,
) -> BTreeMap<String, FanControl> {
    let aux_supported = print
        .get("support_aux_fan")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let chamber_supported = print
        .get("support_chamber_fan")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    fans.iter()
        .filter_map(|(id, speed)| {
            let (kind, controllable) = match id.as_str() {
                "partCooling" => (FanKind::Parts, true),
                "auxiliary" if aux_supported => (FanKind::Auxiliary, true),
                "chamber" if chamber_supported => (FanKind::Exhaust, true),
                // Legacy firmware publishes zero-valued slots for optional
                // fans even when the hardware is absent. Bambu Studio uses
                // these support flags, rather than field presence, to decide
                // whether Aux and Exhaust exist.
                "auxiliary" | "chamber" => return None,
                "heatbreak" => (FanKind::Hotend, false),
                _ => (FanKind::Unknown, false),
            };
            Some((
                id.clone(),
                FanControl {
                    kind,
                    speed_percent: Some(*speed),
                    mode: FanMode::Manual,
                    minimum_percent: 0,
                    maximum_percent: 100,
                    controllable,
                },
            ))
        })
        .collect()
}

fn airduct_fan_controls(print: &Map<String, Value>) -> Option<BTreeMap<String, FanControl>> {
    let airduct = print.get("device")?.get("airduct")?;
    let current_mode = integer(airduct.get("modeCur")).unwrap_or(-1);
    let mode_rules = airduct
        .get("modeList")
        .and_then(Value::as_array)
        .and_then(|modes| {
            modes
                .iter()
                .find(|mode| integer(mode.get("modeId")).is_some_and(|mode| mode == current_mode))
        })
        .map(|mode| {
            (
                encoded_fan_ids(mode.get("ctrl")),
                encoded_fan_ids(mode.get("off")),
            )
        });
    let mut controls = BTreeMap::new();
    for part in airduct.get("parts")?.as_array()? {
        let Some(packed_id) = integer(part.get("id")) else {
            continue;
        };
        if packed_id & 0xf != 0 {
            continue;
        }
        let part_id = (packed_id >> 4) & 0xff;
        let kind = fan_kind(part_id);
        let key = fan_key(part_id);
        // Bambu Studio reads only the low byte of `state` as the percentage.
        // What the upper bits carry is not established, so they are dropped
        // rather than interpreted.
        let state = integer(part.get("state")).map(|state| normalize_airduct_percent(state & 0xff));
        let range = integer(part.get("range"))
            .and_then(|range| u32::try_from(range).ok())
            .unwrap_or(100 << 16);
        let minimum = normalize_airduct_percent(i64::from(range & 0xffff));
        let maximum = normalize_airduct_percent(i64::from(range >> 16));
        let mode = match &mode_rules {
            None => FanMode::Manual,
            Some((controllable, _)) if controllable.contains(&part_id) => FanMode::Manual,
            Some((_, forced_off)) if forced_off.contains(&part_id) => FanMode::Off,
            Some(_) => FanMode::Auto,
        };
        // On H2-class printers, `off` is the current switch state for the
        // user-facing Parts, Aux, and Exhaust controls. Bambu Studio can turn
        // those fans back on; it is not a telemetry-only mode. Heat and the
        // internal fans remain automatic unless the mode explicitly lists
        // them as manually controlled.
        let controllable = mode == FanMode::Manual
            || (mode == FanMode::Off
                && matches!(kind, FanKind::Parts | FanKind::Auxiliary | FanKind::Exhaust));
        controls.insert(
            key,
            FanControl {
                kind,
                speed_percent: state,
                mode,
                minimum_percent: minimum,
                maximum_percent: maximum.max(minimum),
                controllable,
            },
        );
    }
    Some(controls)
}

fn encoded_fan_ids(value: Option<&Value>) -> Vec<i64> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| integer(Some(value)))
        .map(|value| value >> 4)
        .collect()
}

fn normalize_airduct_percent(value: i64) -> u8 {
    value.clamp(0, 100).try_into().unwrap_or_default()
}

fn fan_kind(id: i64) -> FanKind {
    match id {
        0 | 4 => FanKind::Hotend,
        1 => FanKind::Parts,
        2 | 10 => FanKind::Auxiliary,
        3 => FanKind::Exhaust,
        5 => FanKind::Mainboard,
        6 => FanKind::Heat,
        _ => FanKind::Unknown,
    }
}

fn fan_key(id: i64) -> String {
    match id {
        0 => "hotend".to_owned(),
        1 => "parts".to_owned(),
        2 => "auxiliary".to_owned(),
        3 => "exhaust".to_owned(),
        4 => "hotendSecondary".to_owned(),
        5 => "mainboard".to_owned(),
        6 => "heat".to_owned(),
        10 => "auxiliarySecondary".to_owned(),
        _ => format!("fan{id}"),
    }
}

fn light_controls(lights: &BTreeMap<String, String>) -> BTreeMap<String, LightControl> {
    let mut controls = BTreeMap::new();
    if let Some(mode) = lights
        .get("chamber_light")
        .or_else(|| lights.get("chamber_light2"))
    {
        controls.insert(
            "lamp".to_owned(),
            LightControl {
                kind: LightKind::Lamp,
                mode: light_mode(mode),
                controllable: lights.contains_key("chamber_light"),
            },
        );
    }
    for (id, mode) in lights {
        if matches!(id.as_str(), "chamber_light" | "chamber_light2") {
            continue;
        }
        controls.insert(
            id.clone(),
            LightControl {
                kind: if id == "work_light" {
                    LightKind::Work
                } else {
                    LightKind::Unknown
                },
                mode: light_mode(mode),
                controllable: false,
            },
        );
    }
    controls
}

fn light_mode(mode: &str) -> LightMode {
    match mode {
        "on" => LightMode::On,
        "off" => LightMode::Off,
        "flashing" => LightMode::Flashing,
        _ => LightMode::Unknown,
    }
}

/// Remaining time is reported in minutes; H2-class firmware renames the field.
fn time_estimates(print: &Map<String, Value>) -> Option<TimeEstimates> {
    let minutes = integer(print.get("mc_remaining_time"))
        .or_else(|| integer(print.get("remain_time")))?
        .max(0);
    Some(TimeEstimates {
        elapsed_seconds: 0,
        remaining_seconds: (minutes * 60).try_into().ok(),
        total_seconds: None,
    })
}

fn speed_level(print: &Map<String, Value>) -> Option<String> {
    let level = integer(print.get("spd_lvl"))?;
    Some(
        match level {
            1 => "silent",
            2 => "standard",
            3 => "sport",
            4 => "ludicrous",
            _ => return Some(level.to_string()),
        }
        .to_owned(),
    )
}

/// H2-class firmware sends the signal as `"-69dBm"` rather than a number.
fn wifi(print: &Map<String, Value>) -> Option<Wifi> {
    let raw = print.get("wifi_signal")?;
    let signal = integer(Some(raw)).or_else(|| {
        let text = raw.as_str()?.trim();
        text.strip_suffix("dBm")
            .or_else(|| text.strip_suffix("dbm"))
            .unwrap_or(text)
            .trim()
            .parse()
            .ok()
    })?;
    Some(Wifi {
        signal_dbm: signal.try_into().ok()?,
    })
}

fn lights(report: &Value) -> BTreeMap<String, String> {
    lights_report(report)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let node = string(entry.get("node")).filter(|value| !value.is_empty())?;
                    let mode = string(entry.get("mode")).filter(|value| !value.is_empty())?;
                    Some((node, mode))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn stage_code(print: &Map<String, Value>) -> Option<u8> {
    integer(print.get("stg_cur"))
        .filter(|stage| (0..=254).contains(stage))
        .and_then(|stage| stage.try_into().ok())
}

fn stage(print: &Map<String, Value>, state: PrinterState) -> Option<&'static str> {
    if !matches!(state, PrinterState::Printing | PrinterState::Paused) {
        return None;
    }
    match stage_code(print)? {
        0 => Some("printing"),
        1 => Some("auto_bed_leveling"),
        2 => Some("heatbed_preheating"),
        3 => Some("vibration_compensation"),
        4 => Some("changing_filament"),
        5 => Some("m400_pause"),
        6 => Some("paused_filament_runout"),
        7 => Some("heating_nozzle"),
        8 => Some("calibrating_dynamic_flow"),
        9 => Some("scanning_bed_surface"),
        10 => Some("inspecting_first_layer"),
        11 => Some("identifying_build_plate_type"),
        12 => Some("calibrating_micro_lidar"),
        13 => Some("homing_toolhead"),
        14 => Some("cleaning_nozzle_tip"),
        15 => Some("checking_extruder_temperature"),
        16 => Some("paused_by_user"),
        17 => Some("paused_front_cover_fell_off"),
        18 => Some("calibrating_micro_lidar"),
        19 => Some("calibrating_flow_ratio"),
        20 => Some("paused_nozzle_temperature_malfunction"),
        21 => Some("paused_heatbed_temperature_malfunction"),
        22 => Some("unloading_filament"),
        23 => Some("paused_step_loss"),
        24 => Some("loading_filament"),
        25 => Some("motor_noise_cancellation"),
        26 => Some("paused_ams_offline"),
        27 => Some("paused_low_heatbreak_fan"),
        28 => Some("paused_chamber_temperature_control"),
        29 => Some("cooling_chamber"),
        30 => Some("paused_by_gcode"),
        31 => Some("motor_noise_showcase"),
        32 => Some("paused_nozzle_clumping"),
        33 => Some("paused_cutter_error"),
        34 => Some("paused_first_layer_error"),
        35 => Some("paused_nozzle_clog"),
        36 => Some("measuring_motion_precision"),
        37 => Some("enhancing_motion_precision"),
        38 => Some("measuring_motion_accuracy"),
        39 => Some("calibrating_nozzle_offset"),
        40 => Some("high_temperature_bed_leveling"),
        41 => Some("checking_quick_release_lever"),
        42 => Some("checking_door_and_top_cover"),
        43 => Some("laser_calibration"),
        44 => Some("checking_build_platform"),
        45 => Some("confirming_birdseye_camera_location"),
        46 => Some("calibrating_birdseye_camera"),
        47 => Some("bed_leveling_phase_1"),
        48 => Some("bed_leveling_phase_2"),
        49 => Some("heating_chamber"),
        50 => Some("adjusting_heatbed_temperature"),
        51 => Some("printing_calibration_lines"),
        52 => Some("checking_material"),
        53 => Some("calibrating_live_view_camera"),
        54 => Some("waiting_for_heatbed_temperature"),
        55 => Some("checking_material_position"),
        56 => Some("calibrating_cutting_module_offset"),
        57 => Some("measuring_surface"),
        58 => Some("thermal_preconditioning"),
        59 => Some("homing_blade_holder"),
        60 => Some("calibrating_camera_offset"),
        61 => Some("calibrating_blade_holder_position"),
        62 => Some("hotend_pick_and_place_test"),
        63 => Some("waiting_for_chamber_temperature"),
        64 => Some("preparing_hotend"),
        65 => Some("calibrating_nozzle_clumping_detection"),
        66 => Some("purifying_chamber_air"),
        67 => Some("measuring_rotary_attachment"),
        68 => Some("moving_toolhead_above_purge_chute"),
        69 => Some("cooling_nozzle"),
        70 => Some("moving_toolhead_to_heatbed_center"),
        71 => Some("active_arc_fitting"),
        72 => Some("detecting_hotend_type"),
        73 => Some("detecting_build_plate_alignment"),
        74 => Some("detecting_heatbed_surface_foreign_objects"),
        75 => Some("detecting_heatbed_underside_foreign_objects"),
        76 => Some("pre_extruding"),
        77 => Some("preparing_ams"),
        _ => None,
    }
}

fn print_meta(print: &Map<String, Value>) -> Option<PrintMeta> {
    let file_name = string(print.get("gcode_file"))
        .filter(|value| !value.is_empty())
        .or_else(|| string(print.get("subtask_name")).filter(|value| !value.is_empty()))?;
    Some(PrintMeta {
        file_name,
        file_size: integer(print.get("file_size"))
            .filter(|value| *value > 0)
            .and_then(|value| value.try_into().ok()),
        nozzle_diameter: number(print.get("nozzle_diameter")).filter(|value| *value > 0.0),
        bed_type: string(print.get("bed_type")).filter(|value| !value.is_empty()),
        plate_index: integer(print.get("plate_idx"))
            .or_else(|| integer(print.get("plate_id")))
            .filter(|value| *value >= 0)
            .and_then(|value| value.try_into().ok()),
        plate_count: integer(print.get("plate_cnt"))
            .filter(|value| *value > 0)
            .and_then(|value| value.try_into().ok()),
        print_type: string(print.get("print_type")).filter(|value| !value.is_empty()),
        queue_position: integer(print.get("queue_number"))
            .filter(|value| *value >= 0)
            .and_then(|value| value.try_into().ok()),
        queue_total: integer(print.get("queue_total"))
            .filter(|value| *value >= 0)
            .and_then(|value| value.try_into().ok()),
    })
}

/// H2-class firmware nests the timelapse flag inside `ipcam`.
fn timelapse(print: &Map<String, Value>) -> Option<Timelapse> {
    let state = string(print.get("timelapse")).or_else(|| {
        string(
            print
                .get("ipcam")
                .and_then(|ipcam| ipcam.get("timelapse"))
                .or_else(|| print.get("ipcam")?.get("timelapse_stat")),
        )
    })?;
    Some(Timelapse {
        recording: state == "enable",
        progress: None,
        ready: None,
    })
}

fn gcode_position(print: &Map<String, Value>) -> Option<GcodePosition> {
    Some(GcodePosition {
        // ponytail: Z height is not reliably present in pushall, same as Go.
        z_mm: 0.0,
        current_line: integer(print.get("mc_print_line_number"))
            .or_else(|| integer(print.get("cur_line_num")))?,
        total_lines: integer(print.get("total_line_num"))?,
    })
}

fn firmware_version(print: &Map<String, Value>) -> Option<String> {
    string(print.get("ota_version")).filter(|value| !value.is_empty())
}

fn ams_humidity(index: i64) -> Option<(u8, &'static str)> {
    match index {
        5 => Some((1, "very dry")),
        4 => Some((2, "dry")),
        3 => Some((3, "moderate")),
        2 => Some((4, "slightly humid")),
        1 => Some((5, "humid")),
        _ => None,
    }
}

/// `dry_sf_reason` codes: (stable identifier, message). Index = firmware code.
const DRY_BLOCK_REASONS: [(&str, &str); 9] = [
    ("printer_busy", "the printer is busy"),
    (
        "insufficient_power",
        "insufficient power: too many AMS units drying or an external PSU is required",
    ),
    ("ams_busy", "the AMS is busy"),
    (
        "filament_at_outlet",
        "filament is at the AMS outlet; retract it first",
    ),
    (
        "already_starting",
        "the AMS is already starting a drying cycle",
    ),
    (
        "unsupported_in_2d_mode",
        "drying is not available in 2D mode",
    ),
    ("already_drying", "the AMS is already drying"),
    ("firmware_upgrading", "the AMS firmware is upgrading"),
    (
        "external_power_required",
        "plug in the external AMS power adapter",
    ),
];

fn drying_status(code: u64) -> DryingStatus {
    match code {
        0 => DryingStatus::Off,
        1 => DryingStatus::Checking,
        2 => DryingStatus::Drying,
        3 => DryingStatus::Cooling,
        4 => DryingStatus::Stopping,
        5 => DryingStatus::Error,
        6 => DryingStatus::HeatOutOfControl,
        _ => DryingStatus::Unknown,
    }
}

/// Bambuddy's rule: `dry_time` reads 0 through the closing cooling phase, so
/// the phase also counts. HeatOutOfControl is never "expected heat". A
/// countdown under an explicit Off phase is parked, not running: the unit
/// accepted a start and never heated, and its timer stays where it was set.
fn unit_drying_active(minutes: Option<u32>, status: DryingStatus) -> bool {
    (minutes.is_some() && status != DryingStatus::Off)
        || matches!(
            status,
            DryingStatus::Checking | DryingStatus::Drying | DryingStatus::Cooling
        )
}

/// Decides whether a start request should be refused, and why.
///
/// An active unit is refused outright: a stale `blocked_reasons` snapshot
/// from before the cycle started (e.g. real dakota capture: active with
/// `dry_sf_reason: [6]`, code 6 == already_drying) must never let the
/// "already drying" reason fall through and read as a real block on an idle
/// unit, so `already_drying` is dropped before picking the first reason for
/// an inactive unit.
fn start_block_reason(drying: &AmsDrying) -> Option<&'static str> {
    if drying.active {
        return Some("the AMS is already drying");
    }
    let code = drying
        .blocked_reasons
        .iter()
        .find(|reason| **reason != "already_drying")?;
    Some(
        DRY_BLOCK_REASONS
            .iter()
            .find(|(identifier, _)| identifier == code)
            .map_or("the printer refused to start drying", |(_, message)| {
                *message
            }),
    )
}

/// Decides whether a stop request is a no-op: only when the unit is fully
/// idle (`Off`, no time left). Every fault or in-progress state (including
/// `HeatOutOfControl`, `Error`, `Stopping`, and `Unknown`) still sends the
/// stop command, since `drying.active` deliberately excludes those states.
fn stop_is_noop(drying: &AmsDrying) -> bool {
    drying.status == DryingStatus::Off && drying.minutes_remaining.is_none()
}

/// Only the AMS 2 Pro and AMS HT have a heater. The classic AMS (type 1) and
/// the AMS Lite (types 2 and 5) still publish `dry_time: 0`, so a unit whose
/// `info` names one of those gets no block. A unit that does not name its
/// type keeps the block its `dry_time` implies.
fn ams_drying(unit: &Value, remote_dry: bool) -> Option<AmsDrying> {
    if matches!(ams_type(unit), Some(1 | 2 | 5)) {
        return None;
    }
    let minutes = u32::try_from(integer(unit.get("dry_time"))?).ok()?;
    let minutes_remaining = (minutes > 0).then_some(minutes);
    let status = string(unit.get("info"))
        .and_then(|info| u64::from_str_radix(info.trim(), 16).ok())
        .map_or(DryingStatus::Unknown, |info| {
            drying_status((info >> 4) & 0xF)
        });
    let setting = unit.get("dry_setting").and_then(|setting| {
        Some(DryingSetting {
            filament: string(setting.get("dry_filament")).filter(|value| !value.is_empty()),
            temperature_c: integer(setting.get("dry_temperature"))
                .and_then(|value| u16::try_from(value).ok())
                .filter(|value| *value > 0)?,
            hours: integer(setting.get("dry_duration"))
                .and_then(|value| u16::try_from(value).ok())
                .filter(|value| *value > 0)?,
        })
    });
    let blocked_reasons = unit
        .get("dry_sf_reason")
        .and_then(Value::as_array)
        .map(|codes| {
            codes
                .iter()
                .map(|code| {
                    integer(Some(code))
                        .and_then(|code| usize::try_from(code).ok())
                        .and_then(|code| DRY_BLOCK_REASONS.get(code))
                        .map_or("unknown", |(identifier, _)| *identifier)
                })
                .collect()
        })
        .unwrap_or_default();
    Some(AmsDrying {
        status,
        active: unit_drying_active(minutes_remaining, status),
        minutes_remaining,
        setting,
        blocked_reasons,
        controllable: remote_dry,
    })
}

// ponytail: bounds by unit id range (0-3 AMS 2 Pro, 128-135 AMS HT, per
// Bambuddy). The firmware still rejects out-of-range targets; read module
// names (n3f/n3s) from the firmware inventory if a new unit type breaks this.
fn drying_temperature_bounds(ams_id: u32) -> Option<std::ops::RangeInclusive<u16>> {
    match ams_id {
        0..=3 => Some(45..=65),
        128..=135 => Some(45..=85),
        _ => None,
    }
}

fn validate_drying_request(ams_id: u32, request: &DryingRequest) -> Result<(), Error> {
    let bounds =
        drying_temperature_bounds(ams_id).ok_or(Error::Unsupported("drying on this AMS unit"))?;
    let DryingRequest::Start {
        temperature_c,
        hours,
        ..
    } = request
    else {
        return Ok(());
    };
    if !bounds.contains(temperature_c) {
        return Err(Error::InvalidDryingRequest(
            "temperature outside this AMS unit's range",
        ));
    }
    if !(1..=24).contains(hours) {
        return Err(Error::InvalidDryingRequest("duration must be 1-24 hours"));
    }
    Ok(())
}

/// The printer rejects a start with no filament type.
fn drying_filament(requested: Option<&str>, unit: &AmsUnit) -> Result<String, Error> {
    let filament = requested
        .map(str::to_owned)
        .or_else(|| {
            unit.trays
                .iter()
                .find_map(|tray| tray.filament_type.clone())
        })
        .unwrap_or_else(|| "PLA".into())
        .to_ascii_uppercase();
    if filament.is_empty()
        || filament.len() > 16
        || !filament
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'+' | b' '))
    {
        return Err(Error::InvalidDryingRequest("invalid filament type"));
    }
    Ok(filament)
}

/// `start` = `(temperature °C, hours, filament)`; `None` stops the cycle.
fn drying_payload(ams_id: u32, start: Option<(u16, u16, &str)>) -> String {
    let (mode, temp, duration, cooling_temp, filament) = match start {
        Some((temp, hours, filament)) => (1, temp, hours, 20, filament),
        None => (0, 0, 0, 0, ""),
    };
    json!({
        "print": {
            "sequence_id": next_sequence_id(),
            "command": "ams_filament_drying",
            "ams_id": ams_id,
            "mode": mode,
            "filament": filament,
            "temp": temp,
            "duration": duration,
            "humidity": 0,
            "rotate_tray": false,
            "cooling_temp": cooling_temp,
            "close_power_conflict": false,
        }
    })
    .to_string()
}

/// Start is proven once the unit reports Checking or Drying. A countdown alone
/// is not proof, because a unit can hold one without ever heating. Stop is
/// proven once it is neither checking nor drying and has no time left.
fn drying_reached(report: &Value, ams_id: u32, start: bool) -> bool {
    let Some(unit) = report
        .pointer("/print/ams/ams")
        .and_then(Value::as_array)
        .and_then(|units| {
            units
                .iter()
                .find(|unit| integer(unit.get("id")) == Some(i64::from(ams_id)))
        })
    else {
        return false;
    };
    let Some(drying) = ams_drying(unit, false) else {
        return false;
    };
    let running = matches!(drying.status, DryingStatus::Checking | DryingStatus::Drying);
    if start {
        running
    } else {
        !running && drying.minutes_remaining.is_none()
    }
}

fn ams_data(print: &Map<String, Value>) -> Option<AmsData> {
    // Bit 5 is Bambu Studio's `is_support_remote_dry`. P1-class firmware omits
    // `fun2` and silently ignores the command, so absence means screen-only.
    let remote_dry = fun2_bit(print, 5).unwrap_or(false);
    let presence_bits = print
        .get("ams")
        .and_then(|ams| ams.get("tray_exist_bits"))
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| u64::from_str_radix(value.as_str()?.trim(), 16).ok())
        });
    let mut units: Vec<AmsUnit> = print
        .get("ams")
        .and_then(|ams| ams.get("ams"))
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .map(|unit| ams_unit(unit, remote_dry, presence_bits))
                .collect()
        })
        .unwrap_or_default();
    for holder in virtual_tray_units(print) {
        if !(247..=253).contains(&holder.id) {
            units.push(holder);
            continue;
        }
        // A bypass spool feeds rack position 255 - id. It is not an AMS
        // command address. Only overlay an unoccupied, unambiguous rack tray.
        let mut racks = units
            .iter_mut()
            .filter(|unit| matches!(unit.kind.as_deref(), Some("AMS 3H" | "AMS 3P")));
        let Some(rack) = racks.next() else { continue };
        if racks.next().is_some() {
            continue;
        }
        let slot = 255 - holder.id;
        if let Some(tray) = rack
            .trays
            .iter_mut()
            .find(|tray| tray.slot == slot && tray.tray_index.is_some())
            && tray.present != Some(true)
            && (tray.present == Some(false)
                || (tray.tray_info_id.is_none() && tray.filament_type.is_none()))
        {
            let index = tray.tray_index;
            *tray = holder
                .trays
                .into_iter()
                .next()
                .expect("a virtual holder contains one tray");
            tray.slot = slot;
            tray.virtual_slot_id = Some(holder.id);
            tray.tray_index = index;
        }
    }
    let active_filament = active_filament(print, &units);
    (!units.is_empty() || active_filament.is_some()).then_some(AmsData {
        units,
        active_filament,
    })
}

/// `state` bits 4–7 name the active extruder.
fn active_extruder_id(extruder: &Value) -> Option<u8> {
    let state = u32::try_from(integer(extruder.get("state"))?).ok()?;
    u8::try_from((state >> 4) & 0xf).ok()
}

/// Exactly one `info` entry must carry the active id.
fn active_extruder(extruder: &Value) -> Option<&Value> {
    let active_id = i64::from(active_extruder_id(extruder)?);
    let mut matches = extruder
        .get("info")?
        .as_array()?
        .iter()
        .filter(|entry| integer(entry.get("id")) == Some(active_id));
    let entry = matches.next()?;
    matches.next().is_none().then_some(entry)
}

fn active_filament(print: &Map<String, Value>, units: &[AmsUnit]) -> Option<ActiveFilament> {
    if let Some(extruder) = print
        .get("device")
        .and_then(|device| device.get("extruder"))
    {
        let entries = extruder.get("info").and_then(Value::as_array);
        if extruder.get("state").is_some() {
            let entry = active_extruder(extruder)?;
            if let Some(snow) = entry.get("snow") {
                let snow = u16::try_from(integer(Some(snow))?).ok()?;
                return active_from_snow(print, units, snow);
            }
            if entries?.iter().any(|entry| entry.get("snow").is_some()) {
                return None;
            }
        } else if entries
            .is_some_and(|entries| entries.iter().any(|entry| entry.get("snow").is_some()))
        {
            return None;
        }
    }
    match integer(print.get("ams")?.get("tray_now"))? {
        255 => Some(ActiveFilament::None),
        254 => Some(ActiveFilament::External { unit_id: None }),
        index @ 0..=253 => Some(ActiveFilament::Tray {
            tray_index: index.try_into().ok()?,
        }),
        _ => None,
    }
}

fn active_from_snow(
    print: &Map<String, Value>,
    units: &[AmsUnit],
    snow: u16,
) -> Option<ActiveFilament> {
    if snow & 0xff == 0xff {
        // Studio clears a 0xff slot byte, whatever the unit byte, only for a
        // single extruder. Do not apply that sentinel universally or
        // resurrect a retained legacy selection.
        return (observed_extruder_count(print) == Some(1)).then_some(ActiveFilament::None);
    }
    let unit_id = i64::from(snow >> 8);
    let slot = i64::from(snow & 0xff);
    if (247..=253).contains(&unit_id) {
        let tray = units
            .iter()
            .flat_map(|unit| &unit.trays)
            .find(|tray| tray.virtual_slot_id == Some(unit_id as u32))?;
        return Some(ActiveFilament::Tray {
            tray_index: tray.tray_index?,
        });
    }
    if unit_id >= 254 {
        return Some(ActiveFilament::External {
            unit_id: Some(unit_id.try_into().ok()?),
        });
    }
    let raw_unit = print
        .get("ams")
        .and_then(|ams| ams.get("ams"))
        .and_then(Value::as_array)
        .and_then(|entries| {
            entries
                .iter()
                .find(|unit| integer(unit.get("id")) == Some(unit_id))
        });
    if raw_unit.is_some_and(malformed_ams_type) {
        return None;
    }
    let kind = raw_unit.and_then(ams_type);
    match (unit_id, slot, kind) {
        (0..=253, 0..=3, Some(5))
        | (0..=253, 0..=8, Some(6))
        | (0..=253, 0..=6, Some(7))
        | (0..=3, 0..=3, None | Some(1..=3))
        | (128..=152, 0, None | Some(4)) => {}
        _ => return None,
    }
    let tray_index = units
        .iter()
        .find(|unit| i64::from(unit.id) == unit_id)
        .and_then(|unit| unit.trays.iter().find(|tray| i64::from(tray.slot) == slot))
        .and_then(|tray| tray.tray_index)
        .or_else(|| ams_slot_index(unit_id, slot, kind))
        .filter(|index| (0..254).contains(index))?;
    Some(ActiveFilament::Tray { tray_index })
}

fn ams_unit(unit: &Value, remote_dry: bool, presence_bits: Option<u64>) -> AmsUnit {
    // The AMS Lite (types 2 and 5) has no humidity sensor. It publishes the
    // driest ordinal level and a raw value of 0 as filler, not a measurement.
    let lite = matches!(ams_type(unit), Some(2 | 5));
    let humidity = integer(unit.get("humidity"))
        .and_then(ams_humidity)
        .filter(|_| !lite);
    let mut parsed = AmsUnit {
        id: integer(unit.get("id"))
            .and_then(|value| value.try_into().ok())
            .unwrap_or_default(),
        kind: ams_kind(unit),
        humidity_percent: number(unit.get("humidity_raw"))
            .filter(|value| !lite && (0.0..=100.0).contains(value)),
        humidity_index: humidity.map(|(index, _)| index),
        humidity_range: None,
        humidity_level: humidity.map(|(_, level)| level),
        temperature: number(unit.get("temp")).filter(|value| *value > 0.0),
        drying: ams_drying(unit, remote_dry),
        trays: unit
            .get("tray")
            .and_then(Value::as_array)
            .map(|trays| {
                trays
                    .iter()
                    .map(|tray| AmsTray {
                        slot: integer(tray.get("id"))
                            .and_then(|value| value.try_into().ok())
                            .unwrap_or_default(),
                        virtual_slot_id: None,
                        present: ams_tray_present(unit, tray, presence_bits),
                        tray_index: canonical_tray_index(unit, tray),
                        tray_info_id: string(tray.get("tray_info_idx"))
                            .filter(|value| !value.is_empty()),
                        setting_id: string(tray.get("setting_id"))
                            .filter(|value| !value.is_empty()),
                        tag_uid: string(tray.get("tag_uid")).filter(|value| !value.is_empty()),
                        filament_type: string(tray.get("tray_type"))
                            .filter(|value| !value.is_empty()),
                        color: string(tray.get("tray_color")).filter(|value| !value.is_empty()),
                        remaining_percent: integer(tray.get("remain"))
                            .filter(|value| (0..=100).contains(value))
                            .and_then(|value| value.try_into().ok()),
                        remaining_grams: integer(tray.get("remain_g"))
                            .filter(|value| *value >= 0)
                            .and_then(|value| value.try_into().ok()),
                        remaining_grams_estimate: None,
                        nominal_weight_grams: integer(tray.get("tray_weight"))
                            .or_else(|| integer(tray.get("weight")))
                            .filter(|value| *value > 0)
                            .and_then(|value| value.try_into().ok()),
                        diameter_mm: number(tray.get("tray_diameter"))
                            .or_else(|| number(tray.get("diameter")))
                            .filter(|value| *value > 0.0),
                        pressure_advance_k: number(tray.get("k")).filter(|value| *value >= 0.0),
                        pressure_advance_n: number(tray.get("n")).filter(|value| *value >= 0.0),
                        nozzle_temp_min: integer(tray.get("nozzle_temp_min"))
                            .and_then(|value| value.try_into().ok()),
                        nozzle_temp_max: integer(tray.get("nozzle_temp_max"))
                            .and_then(|value| value.try_into().ok()),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    for tray in &mut parsed.trays {
        if tray.present != Some(false)
            && tray.remaining_grams.is_none()
            && tray
                .tray_index
                .is_some_and(|index| (0..254).contains(&index))
            && let (Some(weight), Some(percent)) =
                (tray.nominal_weight_grams, tray.remaining_percent)
        {
            tray.remaining_grams_estimate =
                i32::try_from((i64::from(weight) * i64::from(percent) + 50) / 100).ok();
        }
    }
    parsed
}

/// External spool holders report outside the AMS array: `vt_tray` on the A1
/// Mini, `vir_slot` on the H2. Each loaded holder becomes a single-slot unit,
/// conventionally numbered 254.
fn virtual_tray_units(print: &Map<String, Value>) -> Vec<AmsUnit> {
    let trays = print
        .get("vt_tray")
        .into_iter()
        .chain(
            print
                .get("vir_slot")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default(),
        )
        .filter(|tray| {
            if matches!(integer(tray.get("id")), Some(247..=253)) {
                let metadata = string(tray.get("tray_info_idx")).is_some_and(|s| !s.is_empty())
                    || string(tray.get("tray_type")).is_some_and(|s| !s.is_empty() && s != "Empty");
                return metadata
                    && (tray.get("state").is_none()
                        || integer(tray.get("state"))
                            .is_some_and(|state| state > 1 && state & 5 == 1));
            }
            string(tray.get("tray_type")).is_some_and(|value| !value.is_empty())
                || virtual_tray_color(tray).is_some()
        });
    trays
        .map(|tray| AmsUnit {
            id: integer(tray.get("id"))
                .and_then(|value| value.try_into().ok())
                .unwrap_or(254),
            kind: Some("external".into()),
            humidity_percent: None,
            humidity_index: None,
            humidity_range: None,
            humidity_level: None,
            temperature: None,
            drying: None,
            trays: vec![AmsTray {
                slot: 0,
                present: None,
                virtual_slot_id: None,
                tray_index: integer(tray.get("id"))
                    .and_then(|value| value.try_into().ok())
                    .or(Some(254)),
                tray_info_id: string(tray.get("tray_info_idx")).filter(|value| !value.is_empty()),
                setting_id: string(tray.get("setting_id")).filter(|value| !value.is_empty()),
                tag_uid: string(tray.get("tag_uid")).filter(|value| !value.is_empty()),
                filament_type: string(tray.get("tray_type")).filter(|value| !value.is_empty()),
                color: virtual_tray_color(tray),
                remaining_percent: integer(tray.get("remain"))
                    .filter(|value| *value > 0)
                    .and_then(|value| value.try_into().ok()),
                remaining_grams: integer(tray.get("remain_g"))
                    .filter(|value| *value >= 0)
                    .and_then(|value| value.try_into().ok()),
                remaining_grams_estimate: None,
                nominal_weight_grams: integer(tray.get("tray_weight"))
                    .or_else(|| integer(tray.get("weight")))
                    .filter(|value| *value > 0)
                    .and_then(|value| value.try_into().ok()),
                diameter_mm: number(tray.get("tray_diameter"))
                    .or_else(|| number(tray.get("diameter")))
                    .filter(|value| *value > 0.0),
                pressure_advance_k: number(tray.get("k")).filter(|value| *value >= 0.0),
                pressure_advance_n: number(tray.get("n")).filter(|value| *value >= 0.0),
                nozzle_temp_min: integer(tray.get("nozzle_temp_min"))
                    .filter(|value| *value > 0)
                    .and_then(|value| value.try_into().ok()),
                nozzle_temp_max: integer(tray.get("nozzle_temp_max"))
                    .filter(|value| *value > 0)
                    .and_then(|value| value.try_into().ok()),
            }],
        })
        .collect()
}

fn canonical_tray_index(unit: &Value, tray: &Value) -> Option<i32> {
    if let Some(index) = integer(tray.get("tray_id")).and_then(|value| value.try_into().ok()) {
        return Some(index);
    }
    if malformed_ams_type(unit) {
        return None;
    }
    let unit_id = integer(unit.get("id"))?;
    let slot = integer(tray.get("id"))?;
    ams_slot_index(unit_id, slot, ams_type(unit))
}

/// Studio numbers AMS 3H (type 6) trays from 28 and AMS 3P (type 7) trays
/// from 37, whatever the unit id. Nine and seven slots are the hotend counts
/// of the H3C and P3C profiles; anything past them stays unknown.
fn ams_slot_index(unit_id: i64, slot: i64, kind: Option<u8>) -> Option<i32> {
    let index = match kind {
        Some(5) if (0..4).contains(&slot) => 24 + slot,
        Some(6) if (0..9).contains(&slot) => 28 + slot,
        Some(7) if (0..7).contains(&slot) => 37 + slot,
        Some(6 | 7) => return None,
        _ if unit_id >= 128 => unit_id,
        // An untyped unit numbered 32 or above would land on an AMS HT id.
        _ => unit_id
            .checked_mul(4)?
            .checked_add(slot)
            .filter(|index| *index < 128)?,
    };
    index.try_into().ok()
}

fn ams_type(unit: &Value) -> Option<u8> {
    let info = u64::from_str_radix(unit.get("info")?.as_str()?.trim(), 16).ok()?;
    Some((info & 0xf) as u8)
}

/// Bambu Studio's product name for a decoded unit type. Reports carry no type
/// string of their own, and a type Melt does not decode gets no invented name.
fn ams_kind(unit: &Value) -> Option<String> {
    let name = match ams_type(unit)? {
        1 => "AMS",
        2 | 5 => "AMS Lite",
        3 => "AMS 2 Pro",
        4 => "AMS HT",
        6 => "AMS 3H",
        7 => "AMS 3P",
        _ => return None,
    };
    Some(name.into())
}

fn malformed_ams_type(unit: &Value) -> bool {
    unit.get("info").is_some() && ams_type(unit).is_none()
}

fn ams_tray_present(unit: &Value, tray: &Value, bits: Option<u64>) -> Option<bool> {
    if malformed_ams_type(unit) {
        return None;
    }
    let unit_id = integer(unit.get("id"))?;
    let slot = integer(tray.get("id"))?;
    let bit = match (unit_id, slot, ams_type(unit)) {
        (0..=253, 0..=3, Some(5)) => 24 + slot,
        (0..=253, 0..=8, Some(6)) => 28 + slot,
        (0..=253, 0..=6, Some(7)) => 37 + slot,
        (0..=3, 0..=3, None | Some(1..=3)) => unit_id * 4 + slot,
        (128..=152, 0, None | Some(4)) => 16 + unit_id - 128,
        _ => return None,
    };
    let mask = 1_u64.checked_shl(bit.try_into().ok()?)?;
    Some(bits? & mask != 0)
}

fn virtual_tray_color(tray: &Value) -> Option<String> {
    string(tray.get("tray_color")).filter(|value| !value.is_empty() && value != "00000000")
}

fn validate_storage(writable: bool, free: Option<u64>, required: u64) -> Result<(), Error> {
    if !writable {
        return Err(Error::ReadOnlyStorage);
    }
    if free.is_some_and(|bytes| bytes < required) {
        return Err(Error::InsufficientStorage);
    }
    Ok(())
}

struct ExternalStorage {
    usb: bool,
    read_only: bool,
    total: Option<u64>,
    free: Option<u64>,
}

impl ExternalStorage {
    fn matches(&self, mount: &str) -> bool {
        mount == "udisk" || (!self.usb && matches!(mount, "sdcard" | "root"))
    }

    fn augment(&self, roots: &mut [FileRoot]) {
        // Legacy counters do not identify the medium if both are exposed.
        let mut candidates = roots.iter_mut().filter(|root| self.matches(root.name));
        if let Some(root) = candidates.next()
            && candidates.next().is_none()
        {
            root.writable &= !self.read_only;
            if root.capacity_bytes.is_none() && root.free_bytes.is_none() {
                root.capacity_bytes = self.total;
                root.free_bytes = self.free;
            }
        }
    }
}

// Camera counters are KiB. A storage list, when present, takes precedence
// over the legacy flag (which also represents a USB stick on the P2S).
fn external_storage(print: &Map<String, Value>) -> Option<ExternalStorage> {
    let device = print.get("device");
    let usb = match device.and_then(|device| device.get("storage")) {
        Some(list)
            if list
                .as_array()?
                .iter()
                .any(|entry| entry.get("name").and_then(Value::as_str) == Some("usb")) =>
        {
            true
        }
        Some(_) => return None,
        None if matches!(sd_card_state(print), Some("normal" | "readonly")) => false,
        None => return None,
    };
    let bytes = |field| {
        u64::try_from(integer(device?.get("cam")?.get(field))?)
            .ok()?
            .checked_mul(1024)
    };
    let total = bytes("tl_external_total_kb").filter(|n| *n > 0);
    let free = bytes("tl_external_free_kb").filter(|n| total.is_some_and(|limit| *n <= limit));
    Some(ExternalStorage {
        usb,
        read_only: !usb && sd_card_state(print) == Some("readonly"),
        total,
        free,
    })
}

/// SD card state lives in `home_flag` bits [8:9] rather than a dedicated field.
fn sd_card_state(print: &Map<String, Value>) -> Option<&'static str> {
    match (integer(print.get("home_flag"))? >> 8) & 0x3 {
        0 => Some("none"),
        1 => Some("normal"),
        2 => Some("abnormal"),
        3 => Some("readonly"),
        _ => None,
    }
}

/// `fun` and `fun2` are hex capability masks of arbitrary length.
pub(super) fn hex_mask(print: &Map<String, Value>, field: &str) -> Option<u128> {
    let raw = string(print.get(field)).filter(|value| !value.is_empty())?;
    u128::from_str_radix(raw.trim(), 16).ok()
}

fn fun2_bit(print: &Map<String, Value>, bit: u32) -> Option<bool> {
    Some(hex_mask(print, "fun2")? & (1 << bit) != 0)
}

/// eMMC support is advertised by bit 17 of the hex `fun2` capability mask.
fn has_emmc(print: &Map<String, Value>) -> Option<bool> {
    fun2_bit(print, 17).filter(|supported| *supported)
}

fn string(value: Option<&Value>) -> Option<String> {
    value?.as_str().map(str::to_owned)
}

fn number(value: Option<&Value>) -> Option<f64> {
    value?
        .as_f64()
        .or_else(|| value?.as_i64().map(|value| value as f64))
        .or_else(|| value?.as_str()?.trim().parse().ok())
        .filter(|value: &f64| value.is_finite())
}

fn integer(value: Option<&Value>) -> Option<i64> {
    value?
        .as_i64()
        .or_else(|| value?.as_u64().and_then(|value| value.try_into().ok()))
        .or_else(|| {
            value?
                .as_f64()
                .filter(|value| value.is_finite() && value.fract() == 0.0)
                .and_then(|value| {
                    (i64::MIN as f64..=i64::MAX as f64)
                        .contains(&value)
                        .then_some(value as i64)
                })
        })
        .or_else(|| value?.as_str()?.trim().parse().ok())
}

fn synthetic_job_id(print: &Map<String, Value>, name: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for component in std::iter::once(Some(name.to_owned())).chain(
        [
            "task_id",
            "subtask_id",
            "gcode_start_time",
            "print_start_time",
        ]
        .map(|key| string(print.get(key))),
    ) {
        let Some(component) = component else { continue };
        hash ^= component.len() as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        for byte in component.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("lan-{hash:x}")
}

fn target_matches(heater: Option<&Temperature>, requested: Option<f64>) -> bool {
    let Some(requested) = requested else {
        return true;
    };
    heater
        .and_then(|heater| heater.target_celsius)
        .is_some_and(|reported| (reported - requested).abs() < 0.01)
}

/// Rejects targets no printer accepts before the status refresh. The upper
/// limit belongs to the printer; `validate_temperature_control` applies it.
fn validate_temperature_targets(targets: &TemperatureTargets) -> Result<(), Error> {
    for value in [
        targets.nozzle_celsius,
        targets.bed_celsius,
        targets.chamber_celsius,
    ] {
        if value.is_some_and(|value| !value.is_finite() || value < 0.0) {
            return Err(Error::InvalidTemperatureTarget);
        }
    }
    Ok(())
}

fn validate_jog(delta: crate::moonraker::JogDelta) -> Result<(), Error> {
    if delta.feedrate_mm_per_min == 0 || delta.feedrate_mm_per_min > 24_000 {
        return Err(Error::InvalidMotion);
    }
    for distance in [
        delta.x_millimeters,
        delta.y_millimeters,
        delta.z_millimeters,
    ] {
        if distance
            .is_some_and(|distance| !distance.is_finite() || !(-10.0..=10.0).contains(&distance))
        {
            return Err(Error::InvalidMotion);
        }
    }
    Ok(())
}

fn normalize_device_path(value: &str) -> Result<String, Error> {
    if value.contains('\0') || value.contains('\\') || value.chars().any(char::is_control) {
        return Err(Error::InvalidDevicePath);
    }
    let trimmed = value.trim_matches('/');
    if trimmed.is_empty() {
        return Ok("/".into());
    }
    let segments = trimmed.split('/').collect::<Vec<_>>();
    if segments
        .iter()
        .any(|segment| segment.is_empty() || matches!(*segment, "." | ".."))
    {
        return Err(Error::InvalidDevicePath);
    }
    Ok(format!("/{}", segments.join("/")))
}

fn storage_fallback_allowed(error: &Error) -> bool {
    matches!(
        error,
        Error::Connection | Error::Timeout | Error::InvalidResponse | Error::Unsupported(_)
    )
}

fn destination_path(root: &str, filename: &str) -> Result<String, Error> {
    if root.is_empty() || filename.is_empty() || filename.contains(['/', '\\']) {
        return Err(Error::InvalidDevicePath);
    }
    let separator = if root.ends_with([':', '/']) { "" } else { "/" };
    let destination = format!("{root}{separator}{filename}");
    let path = destination
        .split_once(':')
        .map_or(destination.as_str(), |(_, path)| path);
    normalize_device_path(path)?;
    Ok(destination)
}

fn stage_event(
    stage: PrintStage,
    percent: Option<u8>,
    bytes_transferred: Option<u64>,
    detail: Option<String>,
) -> PrintStageEvent {
    PrintStageEvent {
        stage,
        percent,
        bytes_transferred,
        detail,
    }
}

fn storage_location(
    transport: StorageTransport,
    value: &str,
) -> Result<(&'static str, String), Error> {
    let (requested, path) = value
        .split_once(':')
        .map_or((None, value), |(storage, path)| (Some(storage), path));
    let storage = match requested.map(str::to_ascii_lowercase).as_deref() {
        Some("emmc" | "internal") => "emmc",
        Some("udisk" | "usb" | "external") => "udisk",
        Some("sdcard") => "sdcard",
        Some(_) => return Err(Error::InvalidDevicePath),
        None if transport == super::StorageTransport::Tunnel6000 => "emmc",
        None => FILE_ROOT,
    };
    Ok((storage, normalize_device_path(path)?))
}

fn job_file_url(storage: &str, path: &str, tunnel_storage: bool) -> String {
    if tunnel_storage && matches!(storage, "emmc" | "udisk") {
        format!("brtc://{storage}/{}", path.trim_start_matches('/'))
    } else if storage == "udisk" {
        format!("file:///usb{path}")
    } else if storage == "root" {
        format!("ftp://{}", path.trim_start_matches('/'))
    } else {
        format!("file:///{storage}{path}")
    }
}

fn map_io(error: io::Error) -> Error {
    if is_timeout(&error) {
        Error::Timeout
    } else {
        Error::Connection
    }
}

struct FtpsConnection {
    control: SslStream<TcpStream>,
    connector: SslConnector,
    profile: Profile,
    fingerprint: Option<String>,
    /// Idle budget for one command, reply, or transfer chunk.
    timeout: Duration,
    /// DER-encoded control session, re-decoded per data connection.
    ///
    /// OpenSSL retires an `SSL_SESSION` once it has been used to resume, so the
    /// second transfer would be refused with `522 session reuse required`.
    /// Decoding a fresh object from these bytes keeps every data connection
    /// resumable, which is what the printer's FTP server demands.
    session: Option<Vec<u8>>,
    pending: Vec<u8>,
    last_reply: String,
}

impl FtpsConnection {
    fn open(
        profile: &Profile,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<Self, Error> {
        Self::open_on_port(profile, FTP_PORT, access_code, fingerprint)
    }

    fn open_on_port(
        profile: &Profile,
        port: u16,
        access_code: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Result<Self, Error> {
        let access_code = valid_access_code(access_code)?;
        validate_pin(profile, fingerprint)?;
        let timeout = profile.timeout();
        let connector = tls_connector()?;
        let (control, _) = match open_tls(
            &connector,
            profile,
            port,
            fingerprint,
            true,
            deadline_after(timeout)?,
        ) {
            // Only a handshake that never completed is re-examined: identity
            // and pin failures come from a completed one and stay as they are.
            Err(Error::Tls) if ftp_refused_in_cleartext(profile.host(), port, timeout) => {
                return Err(Error::FileServiceBusy);
            }
            opened => opened?,
        };
        let session = control
            .ssl()
            .session()
            .and_then(|session| session.to_der().ok());
        let mut connection = Self {
            control,
            connector,
            profile: profile.clone(),
            fingerprint: fingerprint.map(str::to_owned),
            timeout,
            session,
            pending: Vec::new(),
            last_reply: String::new(),
        };
        connection.expect(&[220])?;
        let user = connection.command(&format!("USER {MQTT_USERNAME}"))?;
        if user.code == 331 {
            connection.expect_command(&format!("PASS {access_code}"), &[230])?;
        } else if user.code != 230 {
            return Err(if user.code == 530 {
                Error::Authentication
            } else {
                Error::FileTransfer
            });
        }
        connection.expect_command("TYPE I", &[200])?;
        // RFC 4217 leaves the data channel in the clear until PROT P, and the
        // printer refuses a data connection that does not resume this session.
        connection.expect_command("PBSZ 0", &[200])?;
        connection.expect_command("PROT P", &[200])?;
        Ok(connection)
    }

    fn storage_roots(&mut self) -> Result<Vec<FileRoot>, Error> {
        let sdcard = self.directory_exists("/sdcard")?;
        let usb = self.directory_exists("/usb")?;
        let mut roots = Vec::new();
        if sdcard || !usb {
            roots.push(FileRoot {
                name: "sdcard",
                description: if sdcard { "SD card" } else { "Printer storage" },
                writable: true,
                capacity_bytes: None,
                free_bytes: None,
                metadata: BTreeMap::new(),
            });
        }
        if usb {
            roots.push(FileRoot {
                name: "udisk",
                description: "USB storage",
                writable: true,
                capacity_bytes: None,
                free_bytes: None,
                metadata: BTreeMap::new(),
            });
        }
        Ok(roots)
    }

    fn directory_exists(&mut self, path: &str) -> Result<bool, Error> {
        let reply = self.command(&format!("CWD {path}"))?;
        match reply.code {
            250 => {
                if path != "/" {
                    self.expect_command("CWD /", &[250])?;
                }
                Ok(true)
            }
            550 => Ok(false),
            _ => Err(Error::FileTransfer),
        }
    }

    /// Resolves logical storage to the mount layout exposed by this firmware.
    /// Some printers expose `/sdcard`/`/usb`; others make that mount `/`.
    fn resolve_mount(&mut self, storage: &str) -> Result<(&'static str, &'static str), Error> {
        let candidates: &[(&str, &str)] = match storage {
            "udisk" => &[("udisk", "/usb"), ("sdcard", "/sdcard"), ("root", "/")],
            _ => &[("sdcard", "/sdcard"), ("udisk", "/usb"), ("root", "/")],
        };
        for &(name, mount) in candidates {
            if self.directory_exists(mount)? {
                return Ok((name, mount));
            }
        }
        Err(Error::FileTransfer)
    }

    fn resolve_path(&mut self, storage: &str, path: &str) -> Result<(&'static str, String), Error> {
        let (mount_name, mount) = self.resolve_mount(storage)?;
        let path = if mount == "/" {
            path.to_owned()
        } else {
            format!("{mount}/{}", path.trim_start_matches('/'))
        };
        Ok((mount_name, path))
    }

    fn list(
        &mut self,
        path: &str,
        logical_parent: &str,
        root: &'static str,
    ) -> Result<Vec<FileEntry>, Error> {
        let socket = self.passive_socket()?;
        let reply = self.command(&format!("LIST {path}"))?;
        if !matches!(reply.code, 125 | 150) {
            return Err(Error::FileTransfer);
        }
        let mut data = self.start_data_tls(socket)?;
        let bytes = read_data(&mut data, self.timeout)?;
        drop(data);
        self.expect(&[226, 250])?;
        let mut entries = parse_ftp_listing(&bytes, logical_parent, root);
        entries.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(entries)
    }

    fn list_recursive(
        &mut self,
        path: &str,
        logical_path: &str,
        root: &'static str,
    ) -> Result<Vec<FileEntry>, Error> {
        let mut queue = VecDeque::from([(path.to_owned(), logical_path.to_owned(), 0_u8)]);
        let mut all = Vec::new();
        while let Some((directory, logical_directory, depth)) = queue.pop_front() {
            if depth > MAX_LIST_DEPTH {
                return Err(Error::FileTransfer);
            }
            let entries = self.list(&directory, &logical_directory, root)?;
            for entry in entries {
                if entry.entry_type == FileEntryType::Directory {
                    let actual = format!("{}/{}", directory.trim_end_matches('/'), entry.name);
                    queue.push_back((actual, entry.path.clone(), depth.saturating_add(1)));
                }
                all.push(entry);
            }
            if all.len() > MAX_LIST_ENTRIES {
                return Err(Error::FileTransfer);
            }
        }
        all.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(all)
    }

    fn file_exists(&mut self, path: &str) -> Result<bool, Error> {
        let reply = self.command(&format!("SIZE {path}"))?;
        match reply.code {
            213 => Ok(true),
            550 => Ok(false),
            _ => Err(Error::FileTransfer),
        }
    }

    fn download(&mut self, path: &str, destination: &mut dyn Write) -> Result<u64, Error> {
        let socket = self.passive_socket()?;
        let reply = self.command(&format!("RETR {path}"))?;
        if !matches!(reply.code, 125 | 150) {
            return Err(Error::FileTransfer);
        }
        let mut data = self.start_data_tls(socket)?;
        let result = copy_data(&mut data, destination);
        drop(data);
        self.expect(&[226, 250])?;
        result
    }

    /// Stores `source`, whose length `size` sets how long the printer is given.
    fn upload(&mut self, path: &str, source: &mut dyn Read, size: u64) -> Result<u64, Error> {
        let socket = self.passive_socket()?;
        let reply = self.command(&format!("STOR {path}"))?;
        if !matches!(reply.code, 125 | 150) {
            return Err(Error::FileTransfer);
        }
        let mut data = self.start_data_tls(socket)?;
        // The printer is still writing the file out when its last byte is
        // sent. A stalled chunk and the final reply therefore get the time
        // the file needs at the slowest rate Melt accepts: the wait grows
        // with the file, yet a dead printer is still given up on.
        // ponytail: no SIZE read-back, so a reply later than this fails an
        // upload that may have landed.
        let transfer_timeout = crate::moonraker::transfer_timeout(
            self.timeout.saturating_mul(FTP_TRANSFER_TIMEOUT_FACTOR),
            size,
        );
        set_socket_idle_timeout(data.get_ref(), transfer_timeout)?;
        let result = copy_data(source, &mut data);
        let _ = data.flush();
        let command_timeout = self.timeout;
        if result.is_ok() {
            // A strict FTP daemon answers 426 unless the upload ends with a
            // TLS close_notify, so a complete one sends it; a truncated one
            // must not pass for complete. The printer's close_notify is not
            // awaited: several printer FTPS stacks never send one. Closing
            // the data socket and confirming the 226 control reply is the
            // interoperable transfer boundary for affected firmware.
            let _ = data.shutdown();
            // Only a complete transfer is still being written out; a failed
            // one's reply is awaited for as long as any other command's.
            self.timeout = transfer_timeout;
        }
        drop(data);
        let completion = self.expect(&[226, 250]);
        self.timeout = command_timeout;
        completion?;
        result
    }

    /// Opens the passive data socket without handshaking.
    ///
    /// The printer's FTP server does not service the data channel's TLS
    /// handshake until the transfer command has been accepted on the control
    /// channel, so the handshake is deferred to [`Self::start_data_tls`].
    fn passive_socket(&mut self) -> Result<TcpStream, Error> {
        let port = match self.command("EPSV")? {
            FtpReply { code: 229 } => parse_epsv_port(self.last_reply_line()?)?,
            FtpReply {
                code: 500 | 501 | 502 | 504,
            } => {
                let reply = self.command("PASV")?;
                if reply.code != 227 {
                    return Err(Error::FileTransfer);
                }
                parse_pasv_port(self.last_reply_line()?)?
            }
            _ => return Err(Error::FileTransfer),
        };
        let address = SocketAddr::new(
            self.control
                .get_ref()
                .peer_addr()
                .map_err(|_| Error::Connection)?
                .ip(),
            port,
        );
        let deadline = deadline_after(self.timeout)?;
        connect_socket(address, deadline)
    }

    fn start_data_tls(&mut self, socket: TcpStream) -> Result<SslStream<TcpStream>, Error> {
        let deadline = deadline_after(self.timeout)?;
        let session = match &self.session {
            Some(der) => Some(SslSession::from_der(der).map_err(|_| Error::Tls)?),
            None => None,
        };
        let (data, _) = open_tls_socket(
            &self.connector,
            &self.profile,
            socket,
            self.fingerprint.as_deref(),
            true,
            deadline,
            session.as_deref(),
        )?;
        set_socket_idle_timeout(data.get_ref(), self.timeout)?;
        Ok(data)
    }

    fn command(&mut self, command: &str) -> Result<FtpReply, Error> {
        if command.contains(['\r', '\n']) {
            return Err(Error::InvalidDevicePath);
        }
        set_socket_idle_timeout(self.control.get_ref(), self.timeout)?;
        // The A1 firmware parses one TLS record per command, so the terminator
        // has to share a record with the verb or every later reply is off by one.
        let line = format!("{command}\r\n");
        self.control
            .write_all(line.as_bytes())
            .and_then(|_| self.control.flush())
            .map_err(map_io)?;
        self.read_reply()
    }

    fn expect_command(&mut self, command: &str, accepted: &[u16]) -> Result<(), Error> {
        let reply = self.command(command)?;
        if accepted.contains(&reply.code) {
            Ok(())
        } else if reply.code == 530 {
            Err(Error::Authentication)
        } else {
            Err(Error::FileTransfer)
        }
    }

    fn expect(&mut self, accepted: &[u16]) -> Result<(), Error> {
        let reply = self.read_reply()?;
        if accepted.contains(&reply.code) {
            Ok(())
        } else if reply.code == 530 {
            Err(Error::Authentication)
        } else {
            Err(Error::FileTransfer)
        }
    }

    fn read_reply(&mut self) -> Result<FtpReply, Error> {
        let first = self.read_line()?;
        let (code, separator) = parse_ftp_reply(&first)?;
        if separator == b'-' {
            loop {
                let line = self.read_line()?;
                let (end_code, end_separator) = parse_ftp_reply(&line)?;
                if end_code == code && end_separator == b' ' {
                    break;
                }
            }
        }
        self.last_reply = first;
        Ok(FtpReply { code })
    }

    fn last_reply_line(&self) -> Result<&str, Error> {
        (!self.last_reply.is_empty())
            .then_some(self.last_reply.as_str())
            .ok_or(Error::InvalidResponse)
    }

    fn read_line(&mut self) -> Result<String, Error> {
        loop {
            if let Some(index) = self.pending.iter().position(|byte| *byte == b'\n') {
                let line = self.pending.drain(..=index).collect::<Vec<_>>();
                if line.len() > MAX_FTP_REPLY_SIZE {
                    return Err(Error::InvalidResponse);
                }
                return String::from_utf8(line)
                    .map(|line| line.trim_end_matches(['\r', '\n']).to_owned())
                    .map_err(|_| Error::InvalidResponse);
            }
            if self.pending.len() >= MAX_FTP_REPLY_SIZE {
                return Err(Error::InvalidResponse);
            }
            set_socket_idle_timeout(self.control.get_ref(), self.timeout)?;
            let mut buffer = [0; 1024];
            let read = self.control.read(&mut buffer).map_err(map_io)?;
            if read == 0 {
                return Err(Error::Connection);
            }
            self.pending.extend_from_slice(&buffer[..read]);
        }
    }

    fn quit(&mut self) {
        let _ = self.command("QUIT");
    }
}

/// Reports whether the FTP port greets a plain connection with `421`.
///
/// A printer whose FTP service has no session left answers its implicit-TLS
/// port in cleartext, which the client sees as a failed handshake. That
/// handshake has consumed the reply, so one more connection reads it again.
/// Nothing is sent on it.
fn ftp_refused_in_cleartext(host: &str, port: u16, timeout: Duration) -> bool {
    let Ok(deadline) = deadline_after(timeout.min(FTP_CLEARTEXT_PROBE_TIMEOUT)) else {
        return false;
    };
    let mut greeting = [0; 4];
    resolve_and_connect(host, port, deadline)
        .is_ok_and(|mut socket| socket.read_exact(&mut greeting).is_ok())
        && matches!(&greeting, b"421 " | b"421-")
}

struct FtpReply {
    code: u16,
}

fn parse_ftp_reply(line: &str) -> Result<(u16, u8), Error> {
    let bytes = line.as_bytes();
    if bytes.len() < 4
        || !bytes[..3].iter().all(u8::is_ascii_digit)
        || !matches!(bytes[3], b' ' | b'-')
    {
        return Err(Error::InvalidResponse);
    }
    let code = line[..3].parse().map_err(|_| Error::InvalidResponse)?;
    Ok((code, bytes[3]))
}

fn parse_epsv_port(line: &str) -> Result<u16, Error> {
    let start = line.find('(').ok_or(Error::InvalidResponse)?;
    let end = line[start + 1..]
        .find(')')
        .map(|index| start + index + 1)
        .ok_or(Error::InvalidResponse)?;
    let value = &line[start + 1..end];
    let delimiter = value
        .as_bytes()
        .first()
        .copied()
        .ok_or(Error::InvalidResponse)?;
    let parts = value.split(char::from(delimiter)).collect::<Vec<_>>();
    if parts.len() != 5 || !parts[..3].iter().all(|part| part.is_empty()) {
        return Err(Error::InvalidResponse);
    }
    parts[3].parse().map_err(|_| Error::InvalidResponse)
}

fn parse_pasv_port(line: &str) -> Result<u16, Error> {
    let start = line.find('(').ok_or(Error::InvalidResponse)?;
    let end = line[start + 1..]
        .find(')')
        .map(|index| start + index + 1)
        .ok_or(Error::InvalidResponse)?;
    let numbers = line[start + 1..end]
        .split(',')
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::InvalidResponse)?;
    if numbers.len() != 6 {
        return Err(Error::InvalidResponse);
    }
    Ok(u16::from(numbers[4]) << 8 | u16::from(numbers[5]))
}

fn read_data(data: &mut SslStream<TcpStream>, timeout: Duration) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        set_socket_idle_timeout(data.get_ref(), timeout)?;
        let read = match data.read(&mut buffer) {
            Ok(read) => read,
            // The printer closes the data connection to mark the end of a
            // listing, sometimes without sending a TLS close_notify first.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => 0,
            Err(error) => return Err(map_io(error)),
        };
        if read == 0 {
            return Ok(bytes);
        }
        if (bytes.len() + read) as u64 > MAX_FTP_LISTING_SIZE {
            return Err(Error::FileTransfer);
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
}

/// Streams a transfer, bounded by the socket idle timeouts set by the caller
/// rather than by a wall clock, so a large file is not cut off part way.
fn copy_data(source: &mut dyn Read, destination: &mut dyn Write) -> Result<u64, Error> {
    let mut buffer = [0; 8192];
    let mut copied = 0_u64;
    loop {
        let read = match source.read(&mut buffer) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => 0,
            Err(error) => return Err(map_io(error)),
        };
        if read == 0 {
            return Ok(copied);
        }
        destination.write_all(&buffer[..read]).map_err(map_io)?;
        copied = copied.checked_add(read as u64).ok_or(Error::FileTransfer)?;
    }
}

fn parse_ftp_listing(bytes: &[u8], parent: &str, root: &'static str) -> Vec<FileEntry> {
    let Ok(listing) = std::str::from_utf8(bytes) else {
        return Vec::new();
    };
    let now = OffsetDateTime::now_utc();
    listing
        .lines()
        .filter_map(|line| parse_ftp_list_line(line, now))
        .filter(|entry| {
            entry.name != "."
                && entry.name != ".."
                && !entry.name.contains('/')
                && !entry.name.contains('\\')
                && !entry.name.chars().any(char::is_control)
        })
        .map(|entry| {
            let path = if parent == "/" {
                format!("/{}", entry.name)
            } else {
                format!("{}/{}", parent.trim_end_matches('/'), entry.name)
            };
            let media_type = crate::moonraker::infer_file_media_type(&path);
            FileEntry {
                name: entry.name,
                root,
                device_path: format!("{root}:{path}"),
                path,
                entry_type: entry.entry_type,
                media_type,
                size_bytes: entry.size_bytes,
                modified_at: entry.modified_at,
                metadata: BTreeMap::new(),
            }
        })
        .collect()
}

struct ParsedFtpEntry {
    name: String,
    entry_type: FileEntryType,
    size_bytes: Option<i64>,
    modified_at: Option<String>,
}

fn parse_ftp_list_line(line: &str, now: OffsetDateTime) -> Option<ParsedFtpEntry> {
    let entry_type = match line.as_bytes().first().copied()? {
        b'd' => FileEntryType::Directory,
        b'-' => FileEntryType::File,
        _ => return None,
    };
    // Mode, links, owner, group, size, month, day, and time or year. The name
    // is whatever follows, taken whole so runs of spaces inside it survive.
    let mut rest = line;
    let mut size = "";
    let (mut month, mut day, mut time_or_year) = ("", "", "");
    for field in 0..8 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        match field {
            4 => size = &rest[..end],
            5 => month = &rest[..end],
            6 => day = &rest[..end],
            7 => time_or_year = &rest[..end],
            _ => {}
        }
        rest = &rest[end..];
    }
    let name = rest.trim_start();
    (!name.is_empty()).then(|| ParsedFtpEntry {
        name: name.to_owned(),
        entry_type,
        size_bytes: (entry_type == FileEntryType::File)
            .then(|| size.parse().ok())
            .flatten(),
        modified_at: ftp_modified_at(month, day, time_or_year, now),
    })
}

/// Unix `LIST` output carries either a clock time (recent entries, year
/// implied) or a year (older entries). The implied year is the latest one that
/// places the entry no more than a day after `now`: a printer that reports its
/// local time is up to 14 hours ahead of UTC, and its file is not a year old.
fn ftp_modified_at(
    month: &str,
    day: &str,
    time_or_year: &str,
    now: OffsetDateTime,
) -> Option<String> {
    let month = match month {
        "Jan" => Month::January,
        "Feb" => Month::February,
        "Mar" => Month::March,
        "Apr" => Month::April,
        "May" => Month::May,
        "Jun" => Month::June,
        "Jul" => Month::July,
        "Aug" => Month::August,
        "Sep" => Month::September,
        "Oct" => Month::October,
        "Nov" => Month::November,
        "Dec" => Month::December,
        _ => return None,
    };
    let day: u8 = day.parse().ok()?;
    let modified = match time_or_year.split_once(':') {
        Some((hour, minute)) => {
            let time = Time::from_hms(hour.parse().ok()?, minute.parse().ok()?, 0).ok()?;
            let latest = now + FTP_LISTING_CLOCK_SKEW;
            (now.year() - 1..=now.year() + 1)
                .rev()
                .filter_map(|year| Date::from_calendar_date(year, month, day).ok())
                .map(|date| date.with_time(time).assume_utc())
                .find(|modified| *modified <= latest)?
        }
        None => Date::from_calendar_date(time_or_year.parse().ok()?, month, day)
            .ok()?
            .midnight()
            .assume_utc(),
    };
    modified.format(&Rfc3339).ok()
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        net::TcpListener,
        sync::{Arc, mpsc},
        thread,
    };

    use openssl::{
        asn1::Asn1Time,
        bn::BigNum,
        hash::MessageDigest,
        pkey::PKey,
        rsa::Rsa,
        ssl::{SslAcceptor, SslMethod},
        x509::{X509, X509NameBuilder},
    };

    use super::*;
    use crate::{
        bambu::{CameraTransport, CanonicalModel, ModelConflict, ModelFamily, ModelSource},
        firmware_updates::FirmwareUpdateAvailability,
        trace::{Direction, ProtocolTracer},
    };

    #[test]
    fn fan_commands_follow_the_reported_protocol_generation_not_the_key_name() {
        // `auxiliary` exists in both key spaces; only the generation decides.
        let modern: Value =
            serde_json::from_str(&fan_command_payload(true, "auxiliary", 50).unwrap()).unwrap();
        assert_eq!(modern["print"]["command"], "set_fan");
        assert_eq!(modern["print"]["fan_index"], 2);
        assert_eq!(modern["print"]["speed"], 50);

        let legacy: Value =
            serde_json::from_str(&fan_command_payload(false, "auxiliary", 50).unwrap()).unwrap();
        assert_eq!(legacy["print"]["command"], "gcode_line");
        assert_eq!(legacy["print"]["param"], "M106 P2 S128");

        assert!(matches!(
            fan_command_payload(false, "parts", 50),
            Err(Error::Unsupported("requested fan"))
        ));
        assert!(matches!(
            fan_command_payload(true, "nonsense", 50),
            Err(Error::Unsupported("requested fan"))
        ));
    }

    #[test]
    fn airduct_reports_flag_the_modern_fan_protocol() {
        let h2 = parse_status(
            br#"{"print":{"gcode_state":"IDLE","device":{"airduct":{"modeCur":0,"modeList":[],"parts":[{"id":16,"state":75,"range":6553600}]}}}}"#,
        )
        .unwrap();
        assert!(h2.extensions.bambu_lan.as_ref().unwrap().airduct_fans);

        let p1s = parse_status(
            br#"{"print":{"gcode_state":"IDLE","support_aux_fan":true,"cooling_fan_speed":"9"}}"#,
        )
        .unwrap();
        assert!(
            p1s.extensions
                .bambu_lan
                .is_none_or(|extension| !extension.airduct_fans)
        );
    }

    #[derive(Debug)]
    struct BlockingResponseTracer {
        started: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl ProtocolTracer for BlockingResponseTracer {
        fn record(&self, event: TraceEvent) {
            if event.direction == Some(Direction::Response) {
                self.started.send(()).unwrap();
                self.release.lock().unwrap().recv().unwrap();
            }
        }
    }

    #[test]
    fn encodes_mqtt_remaining_lengths_and_rejects_oversized_packets() {
        let mut encoded = Vec::new();
        mqtt_remaining_length(&mut encoded, 321).unwrap();
        assert_eq!(encoded, [0xc1, 0x02]);
        assert!(mqtt_remaining_length(&mut encoded, MAX_MQTT_PACKET_SIZE + 1).is_err());
    }

    #[test]
    fn maps_full_bambu_reports_to_portable_status() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"PRINTING","nozzle_temper":"212.5","nozzle_target_temper":"220","bed_temper":59,"bed_target_temper":60,"mc_percent":61,"layer_num":3,"total_layer_num":100,"subtask_name":"cube.3mf","cooling_fan_speed":"9"}}"#,
        )
        .unwrap();

        assert_eq!(status.state, PrinterState::Printing);
        assert_eq!(status.job.as_ref().unwrap().name, "cube.3mf");
        assert_eq!(status.progress.as_ref().unwrap().percent, 61);
        assert_eq!(
            status.temperatures.unwrap().nozzle.unwrap().target_celsius,
            Some(220.0)
        );
        assert_eq!(status.fans["partCooling"], 60);
    }

    #[test]
    fn reports_valid_wifi_or_packed_network_addresses() {
        let wifi = parse_status(
            br#"{"print":{"gcode_state":"IDLE","wifi_ip":" 192.168.4.20 ","net":{"info":[{"ip":0}]}}}"#,
        )
        .unwrap();
        assert_eq!(
            wifi.extensions.bambu_lan.unwrap().reported_ip.as_deref(),
            Some("192.168.4.20")
        );

        let packed = u32::from_le_bytes([192, 168, 4, 21]);
        let report = serde_json::to_vec(&json!({
            "print": {
                "gcode_state": "IDLE",
                "wifi_ip": "127.0.0.1",
                "net": { "info": [{ "ip": 0 }, { "ip": packed }] }
            }
        }))
        .unwrap();
        let network = parse_status(&report).unwrap();
        assert_eq!(
            network.extensions.bambu_lan.unwrap().reported_ip.as_deref(),
            Some("192.168.4.21")
        );
    }

    #[test]
    fn maps_structured_job_fallbacks_and_preserves_error_codes() {
        let status = parse_status(
            br#"{"print":{"job":{"job_state":"RUNNING"},"percent":42,"prepare_per":87,"gcode_file":"/data/Metadata/plate_2.gcode","plate_idx":2,"plate_cnt":3,"print_type":"local","queue_number":1,"queue_total":4,"print_error":17,"err2":{"img_id":"E17"},"hms":[{"attr":1,"code":2}]}}"#,
        )
        .unwrap();

        assert_eq!(status.state, PrinterState::Printing);
        assert_eq!(status.progress.as_ref().unwrap().percent, 42);
        assert_eq!(
            status.progress.as_ref().unwrap().preparation_percent,
            Some(87)
        );
        let meta = status.print_meta.unwrap();
        assert_eq!(meta.plate_index, Some(2));
        assert_eq!(meta.plate_count, Some(3));
        assert_eq!(meta.queue_position, Some(1));
        assert_eq!(status.errors[0].raw_code.as_deref(), Some("00000011"));
        assert_eq!(status.errors[0].image_id.as_deref(), Some("E17"));
        assert_eq!(
            status.errors[1].raw_code.as_deref(),
            Some("0000-0001-0000-0002")
        );
    }

    #[test]
    fn reports_print_error_beside_a_zero_or_absent_mc_print_error_code() {
        // P2S and H3C firmware publish `"mc_print_error_code": "0"` in every
        // report; older firmware omits the field.
        for other in [
            r#""mc_print_error_code":"0","#,
            r#""mc_print_error_code":0,"#,
            "",
        ] {
            let report = format!(
                r#"{{"print":{{"gcode_state":"RUNNING",{other}"print_error":{}}}}}"#,
                0x0300_4000
            );
            let status = parse_status(report.as_bytes()).unwrap();
            assert_eq!(
                status.errors[0].raw_code.as_deref(),
                Some("03004000"),
                "{other}"
            );
        }

        let legacy = parse_status(
            br#"{"print":{"gcode_state":"RUNNING","mc_print_error_code":"50348032","print_error":0}}"#,
        )
        .unwrap();
        assert_eq!(legacy.errors[0].raw_code.as_deref(), Some("03004000"));
    }

    #[test]
    fn maps_current_bambu_print_stages() {
        let expected = [
            "printing",
            "auto_bed_leveling",
            "heatbed_preheating",
            "vibration_compensation",
            "changing_filament",
            "m400_pause",
            "paused_filament_runout",
            "heating_nozzle",
            "calibrating_dynamic_flow",
            "scanning_bed_surface",
            "inspecting_first_layer",
            "identifying_build_plate_type",
            "calibrating_micro_lidar",
            "homing_toolhead",
            "cleaning_nozzle_tip",
            "checking_extruder_temperature",
            "paused_by_user",
            "paused_front_cover_fell_off",
            "calibrating_micro_lidar",
            "calibrating_flow_ratio",
            "paused_nozzle_temperature_malfunction",
            "paused_heatbed_temperature_malfunction",
            "unloading_filament",
            "paused_step_loss",
            "loading_filament",
            "motor_noise_cancellation",
            "paused_ams_offline",
            "paused_low_heatbreak_fan",
            "paused_chamber_temperature_control",
            "cooling_chamber",
            "paused_by_gcode",
            "motor_noise_showcase",
            "paused_nozzle_clumping",
            "paused_cutter_error",
            "paused_first_layer_error",
            "paused_nozzle_clog",
            "measuring_motion_precision",
            "enhancing_motion_precision",
            "measuring_motion_accuracy",
            "calibrating_nozzle_offset",
            "high_temperature_bed_leveling",
            "checking_quick_release_lever",
            "checking_door_and_top_cover",
            "laser_calibration",
            "checking_build_platform",
            "confirming_birdseye_camera_location",
            "calibrating_birdseye_camera",
            "bed_leveling_phase_1",
            "bed_leveling_phase_2",
            "heating_chamber",
            "adjusting_heatbed_temperature",
            "printing_calibration_lines",
            "checking_material",
            "calibrating_live_view_camera",
            "waiting_for_heatbed_temperature",
            "checking_material_position",
            "calibrating_cutting_module_offset",
            "measuring_surface",
            "thermal_preconditioning",
            "homing_blade_holder",
            "calibrating_camera_offset",
            "calibrating_blade_holder_position",
            "hotend_pick_and_place_test",
            "waiting_for_chamber_temperature",
            "preparing_hotend",
            "calibrating_nozzle_clumping_detection",
            "purifying_chamber_air",
            "measuring_rotary_attachment",
            "moving_toolhead_above_purge_chute",
            "cooling_nozzle",
            "moving_toolhead_to_heatbed_center",
            "active_arc_fitting",
            "detecting_hotend_type",
            "detecting_build_plate_alignment",
            "detecting_heatbed_surface_foreign_objects",
            "detecting_heatbed_underside_foreign_objects",
            "pre_extruding",
            "preparing_ams",
        ];

        for (code, expected) in expected.into_iter().enumerate() {
            let value = serde_json::json!({ "stg_cur": code });
            assert_eq!(
                stage(value.as_object().unwrap(), PrinterState::Printing),
                Some(expected),
                "stage {code}",
            );
        }
    }

    #[test]
    fn preserves_unknown_active_stage_codes_but_hides_idle_sentinels() {
        let unknown =
            parse_status(br#"{"print":{"gcode_state":"PRINTING","stg_cur":82}}"#).unwrap();
        assert_eq!(unknown.stage, None);
        assert_eq!(unknown.stage_code, Some(82));

        let stale_printing =
            parse_status(br#"{"print":{"gcode_state":"IDLE","stg_cur":0}}"#).unwrap();
        assert_eq!(stale_printing.stage, None);
        assert_eq!(stale_printing.stage_code, Some(0));

        for sentinel in [-1, 255] {
            let report = format!(r#"{{"print":{{"gcode_state":"IDLE","stg_cur":{sentinel}}}}}"#);
            let status = parse_status(report.as_bytes()).unwrap();
            assert_eq!(status.stage, None);
            assert_eq!(status.stage_code, None);
        }
    }

    #[test]
    fn explains_the_known_top_cover_hms_alert() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","hms":[{"attr":50370304,"code":196609}]}}"#,
        )
        .unwrap();

        assert_eq!(status.errors.len(), 1);
        assert_eq!(status.errors[0].code, "top_cover_open");
        assert_eq!(status.errors[0].message, "The top cover is open.");
        assert_eq!(
            status.errors[0].raw_code.as_deref(),
            Some("0300-9700-0003-0001")
        );
    }

    #[test]
    fn explains_documented_top_cover_hms_alerts() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","hms":[
                {"attr":50370304,"code":65537},
                {"attr":50370304,"code":65538},
                {"attr":50370304,"code":65539},
                {"attr":50370304,"code":65540}
            ]}}"#,
        )
        .unwrap();

        assert_eq!(
            status
                .errors
                .iter()
                .map(|error| error.code)
                .collect::<Vec<_>>(),
            [
                "top_cover_open",
                "top_cover_front_right_sensor",
                "top_cover_rear_left_sensor",
                "top_laser_protection_plate_missing",
            ]
        );
        assert_eq!(
            status.errors[1].message,
            "The top cover Hall sensor (front right) is abnormal. Check whether its connection wire is loose."
        );
        assert_eq!(
            status.errors[3].raw_code.as_deref(),
            Some("0300-9700-0001-0004")
        );
    }

    #[test]
    fn offline_error_descriptions_use_the_fresh_model_and_preserve_policy() {
        let client = Client::new(Profile::new("printer.local", "09400000000000", true).unwrap());
        let report = format!(
            r#"{{"print":{{"gcode_state":"IDLE","print_error":{},"hms":[{{"attr":{},"code":65537}}]}}}}"#,
            0x0300_4000, 0x0300_0200
        );
        client.observe_runtime_status(report.as_bytes());
        let status = client.parse_status(report.as_bytes()).unwrap();
        assert_eq!(status.errors[0].raw_code.as_deref(), Some("03004000"));
        assert!(status.errors[0].message.starts_with("Z axis homing failed"));
        assert!(!status.errors[0].translations["pt-BR"].is_empty());
        assert!(status.errors[1].message.contains("right nozzle"));
        assert_eq!(
            status.errors[1].raw_code.as_deref(),
            Some("0300-0200-0001-0001")
        );
        assert_eq!(status.errors[1].code, "hardware_error");
        let event = &status.extensions.bambu_lan.unwrap().hms[0];
        assert_eq!(event.severity, crate::moonraker::HmsSeverity::Error);
        assert!(event.alert);
    }

    #[test]
    fn keeps_non_actionable_hms_events_out_of_printer_errors() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","hms":[
                {"attr":83887360,"code":65543},
                {"attr":117448704,"code":196609},
                {"attr":402662144,"code":196610}
            ]}}"#,
        )
        .unwrap();

        assert!(status.errors.is_empty());
        let hms = &status.extensions.bambu_lan.unwrap().hms;
        assert_eq!(hms.len(), 3);
        assert_eq!(hms[0].code, "command_verification_failed");
        assert_eq!(hms[1].code, "ams_auto_refill_in_progress");
        assert_eq!(hms[2].code, "ams_auto_refill_completed");
        assert!(hms.iter().all(|event| !event.alert));
    }

    #[test]
    fn hides_print_errors_the_catalogue_lists_with_blank_text() {
        // 0x05008030 is listed with empty text; 0x11 is not listed at all.
        let hidden = parse_status(
            br#"{"print":{"gcode_state":"RUNNING","print_error":83918896,"hms":[{"attr":83887616,"code":131184}]}}"#,
        )
        .unwrap();
        assert!(hidden.errors.is_empty());
        let hms = &hidden.extensions.bambu_lan.unwrap().hms;
        assert_eq!(hms[0].raw_code, "0500-0600-0002-0070");
        assert!(!hms[0].alert);

        let unlisted =
            parse_status(br#"{"print":{"gcode_state":"RUNNING","print_error":17}}"#).unwrap();
        assert_eq!(unlisted.errors[0].message, "printer reported an error");
        assert_eq!(unlisted.errors[0].raw_code.as_deref(), Some("00000011"));

        // A failed job whose only code is internal has nothing to show.
        let failed =
            parse_status(br#"{"print":{"gcode_state":"FAILED","print_error":83918896}}"#).unwrap();
        assert_eq!(failed.state, PrinterState::Idle);
        assert!(failed.errors.is_empty());
    }

    #[test]
    fn rejects_unsafe_paths_before_the_ftp_transport() {
        for path in ["/../secret", "/models/./cube.3mf", "/bad\nname"] {
            assert!(matches!(
                normalize_device_path(path),
                Err(Error::InvalidDevicePath)
            ));
        }
    }

    #[test]
    fn parses_ftp_entries_without_exposing_parent_paths() {
        let entries = parse_ftp_listing(
            b"drwxr-xr-x 1 root root 0 Jan 01 12:00 models\r\n-rw-r--r--   1 root root    12 Jan 01 12:00 big  cube.3mf\r\n",
            "/",
            "sdcard",
        );

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].device_path, "sdcard:/models");
        assert_eq!(entries[1].size_bytes, Some(12));
        // Runs of spaces inside a name are part of the name on the printer.
        assert_eq!(entries[1].name, "big  cube.3mf");
        assert_eq!(entries[1].device_path, "sdcard:/big  cube.3mf");
    }

    #[test]
    fn ftp_timestamps_resolve_the_year_the_listing_leaves_implicit() {
        let now = OffsetDateTime::parse("2026-12-31T20:00:00Z", &Rfc3339).unwrap();
        let modified = |month, day, time| ftp_modified_at(month, day, time, now);
        // A clock time means the most recent occurrence.
        assert_eq!(
            modified("Dec", "31", "19:59").as_deref(),
            Some("2026-12-31T19:59:00Z")
        );
        // A printer reporting local time runs ahead of UTC, here across the
        // new year; an entry up to a day ahead is not a year old.
        assert_eq!(
            modified("Jan", "1", "20:00").as_deref(),
            Some("2027-01-01T20:00:00Z")
        );
        // Anything further ahead can only be the previous occurrence.
        assert_eq!(
            modified("Jan", "1", "20:01").as_deref(),
            Some("2026-01-01T20:01:00Z")
        );
        // A year in place of the clock means midnight on that day.
        assert_eq!(
            modified("Jun", "19", "2024").as_deref(),
            Some("2024-06-19T00:00:00Z")
        );
        assert_eq!(modified("Foo", "19", "2024"), None);
    }

    #[test]
    fn ams_humidity_keeps_measurements_separate_from_ordinal_levels() {
        let status = parse_status(include_bytes!(
            "../../../../fixtures/bambu/mqtt/p2s-monitoring/report.json"
        ))
        .unwrap();
        let unit = &status.extensions.bambu_lan.unwrap().ams.unwrap().units[0];
        assert_eq!(unit.humidity_percent, Some(16.0));
        assert_eq!(unit.humidity_index, Some(1));
        assert_eq!(unit.humidity_level, Some("very dry"));
        assert_eq!(unit.humidity_range, None);

        for wire_index in 1..=5 {
            let unit = ams_unit(&json!({"humidity": wire_index}), false, None);
            assert_eq!(unit.humidity_index, Some(6 - wire_index as u8));
            assert_eq!(unit.humidity_percent, None);
            assert_eq!(unit.humidity_range, None);
        }
        for wire_index in [0, 6] {
            assert_eq!(
                ams_unit(&json!({"humidity": wire_index}), false, None).humidity_index,
                None
            );
        }
    }

    #[test]
    fn ams_humidity_preserves_zero_fractional_and_unknown_readings() {
        for (raw, expected) in [
            (json!(0), Some(0.0)),
            (json!("0"), Some(0.0)),
            (json!("16.5"), Some(16.5)),
            (json!(100), Some(100.0)),
            (json!(-1), None),
            (json!(101), None),
            (json!("NaN"), None),
            (json!("infinity"), None),
            (Value::Null, None),
        ] {
            let unit = ams_unit(&json!({"humidity": "2", "humidity_raw": raw}), false, None);
            assert_eq!(unit.humidity_percent, expected, "{raw}");
            assert_eq!(unit.humidity_index, Some(4));
        }
    }

    #[test]
    fn ams_lite_fillers_are_not_reported_as_humidity() {
        let status = parse_status(include_bytes!(
            "../../../../fixtures/bambu/mqtt/a1-ams-lite-placeholders/report.json"
        ))
        .unwrap();
        let unit = &status.extensions.bambu_lan.unwrap().ams.unwrap().units[0];
        assert_eq!(unit.humidity_percent, None);
        assert_eq!(unit.humidity_index, None);
        assert_eq!(unit.humidity_level, None);
        assert_eq!(unit.temperature, None);
        assert_eq!(unit.drying, None);

        // The A2L's mixed AMS Lite (type 5) publishes the same fillers.
        let mixed = ams_unit(
            &json!({"id": "16", "info": "30001005", "humidity": "5", "humidity_raw": "0"}),
            false,
            None,
        );
        assert_eq!(mixed.humidity_percent, None);
        assert_eq!(mixed.humidity_index, None);
    }

    #[test]
    fn ams_unit_kind_names_only_the_decoded_info_type() {
        for (unit, expected) in [
            (json!({"info": "1001"}), Some("AMS")),
            (json!({"info": "1002"}), Some("AMS Lite")),
            (json!({"info": "1003"}), Some("AMS 2 Pro")),
            (json!({"info": "2004"}), Some("AMS HT")),
            (json!({"info": "30001005"}), Some("AMS Lite")),
            (json!({"info":"1006"}), Some("AMS 3H")),
            (json!({"info":"1007"}), Some("AMS 3P")),
            // Undecoded, malformed and absent types stay unnamed, and the
            // `ams_type` string no report carries is not consulted.
            (json!({"info": "1000"}), None),
            (json!({"info": "1008"}), None),
            (json!({"info": "zz"}), None),
            (json!({"ams_type": "AMS HT"}), None),
        ] {
            assert_eq!(
                ams_unit(&unit, false, None).kind.as_deref(),
                expected,
                "{unit}"
            );
        }
    }

    #[test]
    fn active_filament_prefers_the_reported_extruder_id_over_list_order_and_legacy() {
        let mut report: Value = serde_json::from_slice(include_bytes!(
            "../../../../fixtures/bambu/mqtt/p2s-monitoring/report.json"
        ))
        .unwrap();
        report["print"]["ams"]["tray_now"] = json!("1");
        let ams = ams_data(report["print"].as_object().unwrap()).unwrap();
        assert_eq!(
            ams.active_filament,
            Some(ActiveFilament::Tray { tray_index: 3 })
        );
        assert_eq!(
            serde_json::to_value(&ams).unwrap()["activeFilament"],
            json!({"state": "tray", "trayIndex": 3})
        );

        for (state, expected) in [(2, 3), (0x12, 5)] {
            let print = json!({"device":{"extruder":{"state":state,"info":[
                {"id":1,"snow":0x0101},{"id":0,"snow":3}
            ]}},"ams":{"tray_now":"0"}});
            assert_eq!(
                active_filament(print.as_object().unwrap(), &[]),
                Some(ActiveFilament::Tray {
                    tray_index: expected
                })
            );
        }
        let print = json!({"device":{"extruder":{"state":1,"info":[{"id":0,"snow":0x8000}]}}});
        assert_eq!(
            active_filament(print.as_object().unwrap(), &[]),
            Some(ActiveFilament::Tray { tray_index: 128 })
        );
        let print = json!({"device":{"extruder":{"state":1,"info":[{"id":0,"snow":0x0602}]}},"ams":{"tray_exist_bits":"4000000","ams":[{"id":"6","info":"1005","tray":[{"id":"2"}]}]}});
        let ams = ams_data(print.as_object().unwrap()).unwrap();
        assert_eq!(
            ams.active_filament,
            Some(ActiveFilament::Tray { tray_index: 26 })
        );
        assert_eq!(ams.units[0].trays[0].present, Some(true));
    }

    #[test]
    fn active_filament_distinguishes_external_unassigned_and_unknown_reports() {
        for (snow, state, expected) in [
            (
                0xff00,
                1,
                Some(ActiveFilament::External { unit_id: Some(255) }),
            ),
            (
                0xfe00,
                2,
                Some(ActiveFilament::External { unit_id: Some(254) }),
            ),
            (0xffff, 1, Some(ActiveFilament::None)),
            (0xffff, 2, None),
            (0xfeff, 1, Some(ActiveFilament::None)),
            (0xfeff, 2, None),
            (0x03ff, 1, Some(ActiveFilament::None)),
            (0x03ff, 2, None),
            (-1, 1, None),
            (0x10000, 1, None),
        ] {
            let print = json!({"device":{"extruder":{"state":state,"info":[{"id":0,"snow":snow}]}},"ams":{"tray_now":"3"}});
            assert_eq!(
                active_filament(print.as_object().unwrap(), &[]),
                expected,
                "{snow}/{state}"
            );
        }
        let report: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/extruder-snow-unassigned/report.json"
        ))
        .unwrap();
        assert_eq!(
            active_filament(report["print"].as_object().unwrap(), &[]),
            Some(ActiveFilament::None)
        );
        for (legacy, expected) in [
            (json!("255"), Some(ActiveFilament::None)),
            (
                json!("254"),
                Some(ActiveFilament::External { unit_id: None }),
            ),
            (json!("129"), Some(ActiveFilament::Tray { tray_index: 129 })),
            (json!(-1), None),
            (json!(256), None),
            (Value::Null, None),
        ] {
            let print = json!({"ams":{"tray_now":legacy}});
            assert_eq!(active_filament(print.as_object().unwrap(), &[]), expected);
        }
        for extruder in [
            json!({"state":0x12,"info":[{"id":0,"snow":3}]}),
            json!({"state":1,"info":[{"id":0,"snow":3},{"id":0,"snow":4}]}),
            json!({"info":[{"id":0,"snow":3}]}),
            json!({"state":0x12,"info":[{"id":1},{"id":0,"snow":3}]}),
        ] {
            let print = json!({"device":{"extruder":extruder},"ams":{"tray_now":"3"}});
            assert_eq!(active_filament(print.as_object().unwrap(), &[]), None);
        }
        let print = json!({"device":{"extruder":{"state":1,"info":[{"id":0,"temp":200}]}},"ams":{"tray_now":"3"}});
        assert_eq!(
            active_filament(print.as_object().unwrap(), &[]),
            Some(ActiveFilament::Tray { tray_index: 3 })
        );
    }

    #[test]
    fn ams_filament_estimates_require_valid_internal_spool_quantities() {
        for (percent, weight, reported, expected) in [
            (json!(41), json!("1000"), Value::Null, Some(410)),
            (json!(50), json!(333), Value::Null, Some(167)),
            (json!(0), json!(1000), Value::Null, Some(0)),
            (json!(100), json!(i32::MAX), Value::Null, Some(i32::MAX)),
            (json!(50), json!(1000), json!(0), None),
            (json!(50), json!(1000), json!(125), None),
            (json!(50), json!(1000), json!(-1), Some(500)),
            (json!(-1), json!(1000), Value::Null, None),
            (json!(101), json!(1000), Value::Null, None),
            (json!(50), json!(0), Value::Null, None),
            (Value::Null, json!(1000), Value::Null, None),
        ] {
            let unit = ams_unit(
                &json!({"id": "0", "tray": [{
                    "id": "0", "remain": percent, "tray_weight": weight, "remain_g": reported
                }]}),
                false,
                None,
            );
            assert_eq!(
                unit.trays[0].remaining_grams_estimate, expected,
                "{percent}/{weight}/{reported}"
            );
            if reported == json!(0) {
                assert_eq!(unit.trays[0].remaining_grams, Some(0));
            }
        }
        let unit = json!({"id": "0", "tray": [{"id": "0", "remain": 50, "tray_weight": 1000}]});
        assert_eq!(
            ams_unit(&unit, false, Some(0)).trays[0].remaining_grams_estimate,
            None
        );
        let print = json!({"vt_tray": {"id": "254", "tray_type": "PLA", "remain": 50, "tray_weight": 1000}});
        assert_eq!(
            virtual_tray_units(print.as_object().unwrap())[0].trays[0].remaining_grams_estimate,
            None
        );
        let external =
            json!({"id": "254", "tray": [{"id": "0", "remain": 50, "tray_weight": 1000}]});
        assert_eq!(
            ams_unit(&external, false, None).trays[0].remaining_grams_estimate,
            None
        );
    }

    #[test]
    fn ams_presence_outranks_cached_material_and_firmware_variant_state() {
        let print = json!({"ams": {"tray_exist_bits": "10001", "ams": [
            {"id": "0", "tray": [
                {"id": "0", "state": 9},
                {"id": "1", "state": 11, "tray_type": "PLA", "remain": 80}
            ]},
            {"id": "128", "tray": [{"id": "0"}]},
            {"id": "129", "tray": [{"id": "0"}]}
        ]}, "vt_tray": {"id": "254", "tray_type": "PLA"}});
        let units = ams_data(print.as_object().unwrap()).unwrap().units;
        assert_eq!(units[0].trays[0].present, Some(true));
        assert_eq!(units[0].trays[1].present, Some(false));
        assert_eq!(units[0].trays[1].filament_type.as_deref(), Some("PLA"));
        assert_eq!(units[1].trays[0].present, Some(true));
        assert_eq!(units[2].trays[0].present, Some(false));
        assert_eq!(units[3].trays[0].present, None);
    }

    #[test]
    fn rack_update_preserves_siblings_and_virtual_spools_are_display_only() {
        let mut report: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/rack-telemetry/h3c-bypass.json"
        ))
        .unwrap();
        merge_status_delta(
            &mut report,
            &json!({"print":{"ams":{"ams":[{"id":32,"tray":[{"id":7,"state":160}]}]}}}),
        );
        let data = ams_data(report["print"].as_object().unwrap()).unwrap();
        assert_eq!(data.units.len(), 1);
        assert_eq!(data.units[0].trays[0].filament_type.as_deref(), Some("PLA"));
        assert_eq!(data.units[0].trays[1].virtual_slot_id, Some(248));
        assert_eq!(
            data.active_filament,
            Some(ActiveFilament::Tray { tray_index: 35 })
        );
        let plate = crate::bambu::PlateManifest {
            filaments: vec![crate::bambu::FilamentRequirement {
                tray_info_id: Some("GFU06".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            crate::bambu::reconcile_filaments(&plate, &data).status,
            MappingStatus::Unavailable
        );
        let mut occupied = report.clone();
        occupied["print"]["ams"]["tray_exist_bits"] = json!("810000000");
        let physical = ams_data(occupied["print"].as_object().unwrap()).unwrap();
        assert_eq!(physical.units[0].trays[1].virtual_slot_id, None);
        merge_status_delta(&mut report, &json!({"print":{"vir_slot":[]}}));
        let cleared = ams_data(report["print"].as_object().unwrap()).unwrap();
        assert_eq!(cleared.units[0].trays[1].filament_type, None);
        assert_eq!(cleared.active_filament, None);
        merge_status_delta(&mut report, &json!({"print":{"ams":{"ams":[]}}}));
        assert_eq!(report["print"]["ams"]["ams"], json!([]));
    }

    #[test]
    fn mounted_tool_beats_a_parked_extruder_only_on_rack_printers() {
        let mut report: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/rack-telemetry/p3c-tool-change.json"
        ))
        .unwrap();
        let mut caps = RuntimeCapabilities::default();
        caps.identity.canonical = CanonicalModel::P3C;
        let read = |report: &Value| {
            parse_status_value_with_capabilities(report, &caps)
                .unwrap()
                .temperatures
                .unwrap()
                .nozzle
                .unwrap()
        };
        assert_eq!(read(&report).current_celsius, 218.);
        assert_eq!(read(&report).target_celsius, Some(220.));
        assert!(
            mounted_tool_temperature(report["print"].as_object().unwrap(), CanonicalModel::H2C)
                .is_none()
        );
        report["print"]["device"]["nozzle"]["info"][1]["id"] = json!(22);
        assert_eq!(read(&report).current_celsius, 181.);
    }

    /// AMS 3H (type 6) and AMS 3P (type 7) have flat tray ranges of their
    /// own, 28 + slot and 37 + slot, which the presence mask and the active
    /// path share. Unit 32 would otherwise be read as an AMS HT id.
    #[test]
    fn rack_ams_types_use_their_own_tray_index_and_presence_ranges() {
        for (report, trays, active) in [
            (
                include_str!("../../../../fixtures/bambu/mqtt/rack-ams-tray-index/ams-3h.json"),
                &[(0, 28, true), (1, 29, false), (2, 30, true), (8, 36, true)][..],
                30,
            ),
            (
                include_str!("../../../../fixtures/bambu/mqtt/rack-ams-tray-index/ams-3p.json"),
                &[(0, 37, true), (3, 40, true), (6, 43, false)][..],
                40,
            ),
        ] {
            let report: Value = serde_json::from_str(report).unwrap();
            let ams = ams_data(report["print"].as_object().unwrap()).unwrap();
            let parsed: Vec<_> = ams.units[0]
                .trays
                .iter()
                .map(|tray| (tray.slot, tray.tray_index, tray.present))
                .collect();
            let expected: Vec<_> = trays
                .iter()
                .map(|(slot, index, present)| (*slot, Some(*index), Some(*present)))
                .collect();
            assert_eq!(parsed, expected);
            assert_eq!(
                ams.active_filament,
                Some(ActiveFilament::Tray { tray_index: active })
            );
        }
        // Slots past the evidenced ranges, and an untyped unit 32, stay unknown.
        for (unit, slot) in [
            (json!({"id": 32, "info": "6"}), 9),
            (json!({"id": 33, "info": "7"}), 7),
            (json!({"id": 32}), 0),
        ] {
            let tray = json!({"id": slot});
            assert_eq!(canonical_tray_index(&unit, &tray), None, "{unit}/{slot}");
            assert_eq!(
                ams_tray_present(&unit, &tray, Some(u64::MAX)),
                None,
                "{unit}/{slot}"
            );
            let snow = (unit["id"].as_i64().unwrap() << 8) | slot;
            let print = json!({"device":{"extruder":{"state":1,"info":[
                {"id":0,"snow":snow}
            ]}},"ams":{"ams":[unit]}});
            assert_eq!(
                active_filament(print.as_object().unwrap(), &[]),
                None,
                "{snow}"
            );
        }
    }

    #[test]
    fn ams_presence_keeps_missing_malformed_and_unsupported_layouts_unknown() {
        let unit = json!({"id": "0", "tray": [{"id": "0", "tray_type": "PLA"}]});
        for mask in [Value::Null, json!("not-hex"), json!(-1)] {
            let print = json!({"ams": {"tray_exist_bits": mask, "ams": [unit]}});
            assert_eq!(
                ams_data(print.as_object().unwrap()).unwrap().units[0].trays[0].present,
                None
            );
        }
        for info in [json!("not-hex"), Value::Null] {
            let unit = json!({"id": "0", "info": info});
            let tray = json!({"id": "0"});
            assert_eq!(ams_tray_present(&unit, &tray, Some(0)), None);
            assert_eq!(canonical_tray_index(&unit, &tray), None);
        }
        for (unit_id, slot, info) in [
            (4, 0, "1"),
            (128, 1, "4"),
            (153, 0, "4"),
            (0, 4, "1"),
            (0, 0, "8"),
        ] {
            assert_eq!(
                ams_tray_present(
                    &json!({"id": unit_id, "info": info}),
                    &json!({"id": slot}),
                    Some(u64::MAX)
                ),
                None
            );
        }
        let unit = json!({"id": "0", "info": "1005", "tray": [{"id": "2"}]});
        let tray = &unit["tray"][0];
        assert_eq!(ams_tray_present(&unit, tray, Some(1 << 26)), Some(true));
        assert_eq!(canonical_tray_index(&unit, tray), Some(26));
        assert_eq!(
            ams_tray_present(&json!({"id": "152"}), &json!({"id": "0"}), Some(1 << 40)),
            Some(true)
        );
    }

    // Sanitized from a 2026-09-19 dakota capture (H2-class, fw 01.02.00.00).
    fn h2_drying_print() -> Value {
        json!({
            "fun2": "2011FF",
            "ams": {"ams": [
                {"id": "0", "info": "10942023", "dry_time": 661, "humidity": "1", "temp": "44.7",
                 "dry_setting": {"dry_duration": 12, "dry_filament": "PLA", "dry_temperature": 45},
                 "dry_sf_reason": [6], "tray": []},
                {"id": "128", "info": "11942124", "dry_time": 661, "temp": "45.0",
                 "dry_setting": {"dry_duration": -1, "dry_filament": "", "dry_temperature": -1},
                 "dry_sf_reason": [], "tray": []}
            ]}
        })
    }

    #[test]
    fn decodes_an_active_remote_capable_drying_cycle() {
        let print = h2_drying_print();
        let units = ams_data(print.as_object().unwrap()).unwrap().units;

        let drying = units[0].drying.as_ref().unwrap();
        assert_eq!(drying.status, DryingStatus::Drying);
        assert!(drying.active);
        assert_eq!(drying.minutes_remaining, Some(661));
        assert_eq!(
            drying.setting,
            Some(DryingSetting {
                filament: Some("PLA".into()),
                temperature_c: 45,
                hours: 12
            })
        );
        assert_eq!(drying.blocked_reasons, vec!["already_drying"]);
        assert!(drying.controllable);
        // `-1` sentinels mean "no setting reported", not a 65535 °C target.
        assert_eq!(units[1].drying.as_ref().unwrap().setting, None);
    }

    #[test]
    fn drying_state_table() {
        // (unit json, fun2, expected status, active, controllable)
        let cases = [
            // georgia: P1-class firmware, drying started on screen, no fun2.
            (
                json!({"id": "128", "info": "142024", "dry_time": 661}),
                None,
                DryingStatus::Drying,
                true,
                false,
            ),
            // alaska: heater-equipped HT unit, idle.
            (
                json!({"id": "128", "info": "2004", "dry_time": 0}),
                None,
                DryingStatus::Off,
                false,
                false,
            ),
            // Cooling phase: dry_time already 0 but the cycle is still live.
            (
                json!({"id": "0", "info": "30", "dry_time": 0}),
                Some("20"),
                DryingStatus::Cooling,
                true,
                true,
            ),
            // Unparseable info with time left: still active, phase unknown.
            (
                json!({"id": "0", "info": "zz", "dry_time": 5}),
                Some("20"),
                DryingStatus::Unknown,
                true,
                true,
            ),
            // HeatOutOfControl is a fault, never an "expected heat" live cycle.
            (
                json!({"id": "0", "info": "60", "dry_time": 0}),
                Some("20"),
                DryingStatus::HeatOutOfControl,
                false,
                true,
            ),
        ];
        for (unit, fun2, status, active, controllable) in cases {
            let mut print = json!({"ams": {"ams": [unit.clone()]}});
            if let Some(fun2) = fun2 {
                print["fun2"] = json!(fun2);
            }
            let units = ams_data(print.as_object().unwrap()).unwrap().units;
            let drying = units[0].drying.as_ref().unwrap_or_else(|| panic!("{unit}"));
            assert_eq!(drying.status, status, "{unit}");
            assert_eq!(drying.active, active, "{unit}");
            assert_eq!(drying.controllable, controllable, "{unit}");
        }
    }

    #[test]
    fn units_without_a_heater_report_no_drying_block() {
        // Classic AMS (type 1) and AMS Lite (types 2 and 5) have no heater,
        // whether or not their firmware publishes a `dry_time` of 0.
        for unit in [
            json!({"id": "0", "info": "1001", "tray": []}),
            json!({"id": "0", "info": "1001", "dry_time": 0, "tray": []}),
            json!({"id": "0", "info": "1002", "dry_time": 0, "tray": []}),
            json!({"id": "16", "info": "30001005", "dry_time": 0, "dry_sf_reason": []}),
        ] {
            let print = json!({"fun2": "20", "ams": {"ams": [unit.clone()]}});
            let units = ams_data(print.as_object().unwrap()).unwrap().units;
            assert_eq!(units[0].drying, None, "{unit}");
        }
    }

    #[test]
    fn unknown_block_reason_codes_are_kept_as_unknown() {
        let print = json!({"fun2": "20", "ams": {"ams": [
            {"id": "0", "info": "0", "dry_time": 0, "dry_sf_reason": [3, 99]}
        ]}});
        let units = ams_data(print.as_object().unwrap()).unwrap().units;
        assert_eq!(
            units[0].drying.as_ref().unwrap().blocked_reasons,
            vec!["filament_at_outlet", "unknown"]
        );
    }

    #[test]
    fn external_spool_holders_become_a_virtual_ams_unit() {
        let print = serde_json::from_str::<Value>(
            r#"{"vt_tray":{"id":"254","tray_type":"PLA","tray_color":"F6DA5AFF","remain":"-1","nozzle_temp_min":"190","nozzle_temp_max":"240"},
                "vir_slot":[{"id":"255","tray_type":"","tray_color":"00000000"}]}"#,
        )
        .unwrap();
        let print = print.as_object().unwrap();

        let units = ams_data(print).unwrap().units;

        // The empty H2 slot is dropped; only the loaded holder is reported.
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].id, 254);
        assert_eq!(units[0].trays[0].slot, 0);
        assert_eq!(units[0].trays[0].filament_type.as_deref(), Some("PLA"));
        assert_eq!(units[0].trays[0].color.as_deref(), Some("F6DA5AFF"));
        // Unknown remaining filament is omitted rather than reported as -1%.
        assert_eq!(units[0].trays[0].remaining_percent, None);
        assert_eq!(units[0].trays[0].nozzle_temp_max, Some(240));
    }

    /// The count is `state` bits 0-3, capped at two, and one when more than
    /// two external inputs mark a nozzle rack. The length of `info` decides
    /// nothing, and a report without `state` leaves the count unknown.
    #[test]
    fn reports_the_observed_extruder_count_from_newer_device_trees() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","device":{"extruder":{"state":2,"info":[{"id":0},{"id":1}]}}}}"#,
        )
        .unwrap();

        assert_eq!(
            status
                .extensions
                .bambu_lan
                .and_then(|extension| extension.extruder_count),
            Some(2)
        );

        let rack: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/extruder-count-state/nozzle-rack.json"
        ))
        .unwrap();
        let over_reported: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/extruder-count-state/over-reported.json"
        ))
        .unwrap();
        for (report, expected) in [
            (rack.clone(), Some(1)),
            (over_reported, Some(2)),
            (
                json!({"print":{"device":{"extruder":{"state":1,"info":[{"id":0},{"id":1}]}}}}),
                Some(1),
            ),
            (
                json!({"print":{"device":{"extruder":{"state":0x112}}}}),
                Some(2),
            ),
            (
                json!({"print":{"device":{"extruder":{"info":[{"id":0},{"id":1}]}}}}),
                None,
            ),
            (
                json!({"print":{"device":{"extruder":{"state":0x10,"info":[{"id":0}]}}}}),
                None,
            ),
        ] {
            assert_eq!(
                observed_extruder_count(report["print"].as_object().unwrap()),
                expected,
                "{report}"
            );
        }
        // The unassigned-path rule reads the same count, so the rack
        // printer's 0xfeff is unassigned although its `state` says two.
        assert_eq!(
            active_filament(rack["print"].as_object().unwrap(), &[]),
            Some(ActiveFilament::None)
        );
    }

    #[test]
    fn dual_nozzle_reports_read_the_active_extruder_temperature() {
        let status = parse_status(include_bytes!(
            "../../../../fixtures/bambu/mqtt/h2d-active-extruder-temperature/report.json"
        ))
        .unwrap();
        // The flat pair in the same report still reads the idle nozzle, 38/0.
        let nozzle = status.temperatures.unwrap().nozzle.unwrap();
        assert_eq!(nozzle.current_celsius, 215.0);
        assert_eq!(nozzle.target_celsius, Some(220.0));

        // Without a decidable active extruder, and on single-extruder reports,
        // the flat pair is still the reading.
        let hot = (220 << 16) | 215;
        for extruder in [
            json!({"info": [{"id": 0, "temp": 38}, {"id": 1, "temp": hot}]}),
            json!({"state": 0x32, "info": [{"id": 0, "temp": 38}, {"id": 1, "temp": hot}]}),
            json!({"state": 0x12, "info": [{"id": 1, "temp": hot}, {"id": 1, "temp": 38}]}),
            json!({"state": 1, "info": [{"id": 0, "temp": hot}]}),
        ] {
            let status = parse_status_value(&json!({"print": {
                "gcode_state": "IDLE",
                "nozzle_temper": 24.5,
                "nozzle_target_temper": 0,
                "device": {"extruder": extruder.clone()}
            }}))
            .unwrap();
            let nozzle = status.temperatures.unwrap().nozzle.unwrap();
            assert_eq!(nozzle.current_celsius, 24.5, "{extruder}");
            assert_eq!(nozzle.target_celsius, Some(0.0), "{extruder}");
        }
    }

    #[test]
    fn maps_h2c_device_controls_with_per_item_modes() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","support_chamber_temp_edit_range":[20,60],"nozzle_temp_range":[20,350],"device":{"bed_temp":3932185,"ctc":{"info":{"temp":2949145}},"extruder":{"info":[{"id":0,"temp":14417951},{"id":1,"temp":14090272}]},"airduct":{"modeCur":0,"modeList":[{"modeId":0,"ctrl":[16,32],"off":[48]}],"parts":[{"id":16,"state":75,"range":6553600},{"id":32,"state":50,"range":6553600},{"id":48,"state":0,"range":6553600},{"id":96,"state":40,"range":6553600}]}}},"lights_report":[{"node":"chamber_light","mode":"on"},{"node":"chamber_light2","mode":"on"},{"node":"work_light","mode":"flashing"}]}"#,
        )
        .unwrap();

        let right = &status.controls.temperatures["nozzleRight"];
        assert_eq!(right.position, Some(ToolPosition::Right));
        assert_eq!(right.current_celsius, Some(31.0));
        assert_eq!(right.target_celsius, Some(220.0));
        assert!(right.controllable);
        let left = &status.controls.temperatures["nozzleLeft"];
        assert_eq!(left.position, Some(ToolPosition::Left));
        assert_eq!(left.target_celsius, Some(215.0));
        let chamber = &status.controls.temperatures["chamber"];
        assert_eq!(chamber.current_celsius, Some(25.0));
        assert_eq!(chamber.target_celsius, Some(45.0));
        assert!(chamber.controllable);

        assert_eq!(status.controls.fans["parts"].mode, FanMode::Manual);
        assert!(status.controls.fans["parts"].controllable);
        assert!(status.controls.fans["auxiliary"].controllable);
        assert_eq!(status.controls.fans["exhaust"].mode, FanMode::Off);
        assert!(status.controls.fans["exhaust"].controllable);
        assert_eq!(status.controls.fans["heat"].mode, FanMode::Auto);
        assert_eq!(status.controls.fans["heat"].speed_percent, Some(40));
        assert!(!status.controls.fans["heat"].controllable);

        assert_eq!(status.controls.lights["lamp"].kind, LightKind::Lamp);
        assert!(status.controls.lights["lamp"].controllable);
        assert_eq!(
            status.controls.lights["work_light"].mode,
            LightMode::Flashing
        );
        assert!(!status.controls.lights["work_light"].controllable);
        assert!(!status.controls.lights.contains_key("chamber_light2"));
        assert!(validate_temperature_control(&status, "nozzleRight", 230.0).is_ok());
        assert!(matches!(
            validate_temperature_control(&status, "nozzle", 230.0),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn maps_h2c_toolhead_airduct_and_hotend_rack_controls() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","cfg":"0","aux":"0","stat":"0","fun":"1000400000000000","device":{"extruder":{"state":18,"info":[{"id":0,"temp":14418120},{"id":1,"temp":14090272}]},"airduct":{"modeCur":0,"subMode":1,"modeList":[{"modeId":0},{"modeId":1},{"modeId":2},{"modeId":3}],"parts":[]},"holder":{"pos":1,"stat":0},"nozzle":{"state":0,"info":[{"id":0,"diameter":0.4,"type":"XH01","stat":0,"p_t":7200,"color_m":"FF0000FF"},{"id":18,"diameter":0.6,"type":"N/A","stat":4}]}}}}"#,
        )
        .unwrap();
        let extension = status.extensions.bambu_lan.as_ref().unwrap();
        assert_eq!(extension.active_extruder, Some(1));
        assert!(extension.extrusion_command);
        let airduct = extension.airduct.as_ref().unwrap();
        assert_eq!((airduct.mode, airduct.filter), (0, Some(true)));
        assert_eq!(airduct.modes, [0, 1, 3]);
        let print = serde_json::from_slice::<Value>(br#"{"device":{"airduct":{"modeCur":1,"modeList":[{"modeId":0},{"modeId":1},{"modeId":3}]}}}"#).unwrap();
        let h2c = super::airduct(print.as_object().unwrap(), CanonicalModel::H2C).unwrap();
        assert_eq!((h2c.modes, h2c.filter), (vec![0, 1], None));

        let rack = extension.hotend_rack.as_ref().unwrap();
        assert_eq!(
            (rack.position, rack.busy, rack.reading),
            ("rowA", false, false)
        );
        assert_eq!(rack.hotends[0].extruder, Some(0));
        assert_eq!(rack.hotends[0].flow, Some("highFlow"));
        assert_eq!(rack.hotends[0].material, Some("hardenedSteel"));
        assert_eq!(rack.hotends[0].print_seconds, Some(7200));
        assert_eq!(rack.hotends[1].slot, Some(2));
        assert_eq!(rack.hotends[1].state, "unknown");

        let payload = |action| {
            let mut value: Value =
                serde_json::from_str(&device_action_payload(&status, action).unwrap()).unwrap();
            value["print"]
                .as_object_mut()
                .unwrap()
                .remove("sequence_id");
            value["print"].clone()
        };
        assert_eq!(
            payload(DeviceAction::SelectExtruder { extruder: 1 }),
            json!({"command":"select_extruder","extruder_index":1})
        );
        assert_eq!(
            payload(DeviceAction::Extrude {
                extruder: 0,
                millimeters: -10
            }),
            json!({"command":"set_extrusion_length","extruder_index":0,"length":-10})
        );
        assert_eq!(
            payload(DeviceAction::Airduct {
                mode: 1,
                submode: -1
            }),
            json!({"command":"set_airduct","modeId":1,"submode":-1})
        );
        assert_eq!(
            payload(DeviceAction::RackRowB),
            json!({"command":"nozzle_holder_ctrl","action":2})
        );
        assert_eq!(
            payload(DeviceAction::RackRead),
            json!({"command":"holder_nozzle_refresh","id":255})
        );
        // The left nozzle is at 31 °C, below Studio's 170 °C extrusion floor.
        assert!(matches!(
            device_action_payload(
                &status,
                DeviceAction::Extrude {
                    extruder: 1,
                    millimeters: 10
                }
            ),
            Err(Error::InvalidMotion)
        ));
        assert!(
            device_action_payload(
                &status,
                DeviceAction::Airduct {
                    mode: 2,
                    submode: -1
                }
            )
            .is_err()
        );
    }

    #[test]
    fn a1_mini_extrudes_with_gcode_and_has_no_rack_or_airduct() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","nozzle_temper":200,"nozzle_target_temper":200}}"#,
        )
        .unwrap();
        let payload: Value = serde_json::from_str(
            &device_action_payload(
                &status,
                DeviceAction::Extrude {
                    extruder: 0,
                    millimeters: 10,
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(payload["print"]["param"], "M83\nG0 E10.0 F900");
        assert!(device_action_payload(&status, DeviceAction::RackHome).is_err());
        assert!(
            device_action_payload(&status, DeviceAction::SelectExtruder { extruder: 1 }).is_err()
        );
    }

    #[test]
    fn explicit_chamber_edit_flag_overrides_the_h2_controller_fallback() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","support_chamber_temp_edit":false,"device":{"ctc":{"info":{"temp":26}}}}}"#,
        )
        .unwrap();

        assert!(!status.controls.temperatures["chamber"].controllable);
    }

    #[test]
    fn omits_the_chamber_filler_on_models_without_a_sensor() {
        let mut report: Value = serde_json::from_slice(include_bytes!(
            "../../../../fixtures/bambu/mqtt/a1-chamber-placeholder/report.json"
        ))
        .unwrap();
        let chamber = |report: &Value, model: &str| {
            let capabilities = RuntimeCapabilities::for_model(model);
            let status = parse_status_value_with_capabilities(report, &capabilities).unwrap();
            assert_eq!(
                status.controls.temperatures.contains_key("chamber"),
                status.temperatures.as_ref().unwrap().chamber.is_some(),
                "{model}"
            );
            status
                .temperatures
                .unwrap()
                .chamber
                .map(|chamber| chamber.current_celsius)
        };
        for model in ["P1P", "P1S", "A1", "A1 mini", "A2L"] {
            assert_eq!(chamber(&report, model), None, "{model}");
        }
        // Sensor-equipped and unidentified printers keep what they report.
        for model in ["X1C", "X1E", "P2S", "H2D", ""] {
            assert_eq!(chamber(&report, model), Some(5.0), "{model}");
        }
        // A flag the printer states itself outranks its model profile.
        report["print"]["support_chamber_temp_display"] = json!(true);
        assert_eq!(chamber(&report, "P1S"), Some(5.0));
    }

    #[test]
    fn rejects_mutation_of_a_telemetry_only_temperature() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","chamber_temper":25,"chamber_target_temper":0}}"#,
        )
        .unwrap();

        assert_eq!(
            status.controls.temperatures["chamber"].current_celsius,
            Some(25.0)
        );
        assert!(matches!(
            validate_temperature_control(&status, "chamber", 40.0),
            Err(Error::Unsupported(
                "requested temperature is telemetry only"
            ))
        ));
    }

    #[test]
    fn temperature_targets_follow_the_printer_range_before_the_fixed_caps() {
        let reported = parse_status(
            br#"{"print":{"gcode_state":"IDLE","nozzle_temper":25,"nozzle_target_temper":0,"bed_temper":25,"bed_target_temper":0,"nozzle_temp_range":[0,350],"bed_temp_range":[0,80]}}"#,
        )
        .unwrap();
        assert!(validate_temperature_control(&reported, "nozzle", 350.0).is_ok());
        assert!(validate_temperature_control(&reported, "nozzle", 351.0).is_err());
        assert!(validate_temperature_control(&reported, "bed", 81.0).is_err());
        // The request-level check must not refuse what the printer allows.
        assert!(
            validate_temperature_targets(&TemperatureTargets {
                nozzle_celsius: Some(350.0),
                ..Default::default()
            })
            .is_ok()
        );

        let silent = parse_status(
            br#"{"print":{"gcode_state":"IDLE","nozzle_temper":25,"nozzle_target_temper":0,"bed_temper":25,"bed_target_temper":0}}"#,
        )
        .unwrap();
        assert!(validate_temperature_control(&silent, "nozzle", 300.0).is_ok());
        for (item, target) in [
            ("nozzle", 301.0),
            ("bed", 121.0),
            ("bed", -1.0),
            ("nozzle", f64::NAN),
        ] {
            assert!(
                matches!(
                    validate_temperature_control(&silent, item, target),
                    Err(Error::InvalidTemperatureTarget)
                ),
                "{item} {target}"
            );
        }
    }

    #[test]
    fn a_zero_target_switches_a_heater_off_below_the_reported_minimum() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","nozzle_temper":210,"nozzle_target_temper":210,"nozzle_temp_range":[20,350],"chamber_temper":25}}"#,
        )
        .unwrap();
        assert!(validate_temperature_control(&status, "nozzle", 0.0).is_ok());
        assert!(validate_temperature_control(&status, "nozzle", 20.0).is_ok());
        assert!(matches!(
            validate_temperature_control(&status, "nozzle", 10.0),
            Err(Error::InvalidTemperatureTarget)
        ));
        // Off is still a command: a telemetry-only entry cannot take it.
        assert!(matches!(
            validate_temperature_control(&status, "chamber", 0.0),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn filters_unsupported_legacy_slots_but_keeps_real_fan_telemetry() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"IDLE","support_aux_fan":false,"support_chamber_fan":true,"cooling_fan_speed":"6","big_fan1_speed":"3","big_fan2_speed":"9","heatbreak_fan_speed":"15"}}"#,
        )
        .unwrap();

        assert!(status.controls.fans["partCooling"].controllable);
        assert!(!status.controls.fans.contains_key("auxiliary"));
        assert!(status.controls.fans["chamber"].controllable);
        assert!(!status.controls.fans["heatbreak"].controllable);
        assert_eq!(status.controls.fans["heatbreak"].speed_percent, Some(100));

        let a1_mini = parse_status(
            br#"{"print":{"gcode_state":"IDLE","support_aux_fan":false,"support_chamber_fan":false,"cooling_fan_speed":"0","big_fan1_speed":"0","big_fan2_speed":"0","heatbreak_fan_speed":"0"}}"#,
        )
        .unwrap();
        assert_eq!(
            a1_mini
                .controls
                .fans
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["heatbreak", "partCooling"]
        );
    }

    #[test]
    fn fan_acceptance_reads_the_control_map_the_command_targets() {
        // H2-class: fans live under device.airduct and never appear in
        // `Status::fans`, so the legacy map cannot confirm the command.
        let airduct: Value = serde_json::from_str(
            r#"{"print":{"gcode_state":"IDLE","device":{"airduct":{"modeCur":0,"modeList":[{"modeId":0,"ctrl":[16,32],"off":[48]}],"parts":[{"id":16,"state":75,"range":6553600},{"id":48,"state":0,"range":6553600}]}}}}"#,
        )
        .unwrap();
        let capabilities = RuntimeCapabilities::default();
        assert!(fan_speed_matches(&airduct, "parts", 75, &capabilities));
        assert!(!fan_speed_matches(&airduct, "parts", 40, &capabilities));
        assert!(!fan_speed_matches(
            &airduct,
            "partCooling",
            75,
            &capabilities
        ));

        // Legacy firmware still reports a 0-15 scale, so the tolerance holds.
        let legacy: Value = serde_json::from_str(
            r#"{"print":{"gcode_state":"IDLE","support_aux_fan":true,"cooling_fan_speed":"9","big_fan1_speed":"3"}}"#,
        )
        .unwrap();
        assert!(fan_speed_matches(&legacy, "partCooling", 60, &capabilities));
        assert!(fan_speed_matches(&legacy, "auxiliary", 20, &capabilities));
        assert!(!fan_speed_matches(
            &legacy,
            "partCooling",
            10,
            &capabilities
        ));
    }

    #[test]
    fn airduct_state_is_the_low_byte_and_ranges_are_whole_percentages() {
        let status = parse_status(include_bytes!(
            "../../../../fixtures/bambu/mqtt/h2s-airduct-fans/report.json"
        ))
        .unwrap();
        let fans = &status.controls.fans;
        assert_eq!(fans["parts"].speed_percent, Some(10));
        assert_eq!(fans["heat"].speed_percent, Some(100));
        assert_eq!(
            (fans["parts"].minimum_percent, fans["parts"].maximum_percent),
            (0, 100)
        );

        // Bambu Studio keeps eight bits of `state`; 331 is 75 with bit 8 set.
        let masked = parse_status(
            br#"{"print":{"gcode_state":"IDLE","device":{"airduct":{"parts":[{"id":16,"state":331,"range":6553600}]}}}}"#,
        )
        .unwrap();
        assert_eq!(masked.controls.fans["parts"].speed_percent, Some(75));
    }

    #[test]
    fn command_rejections_are_scoped_to_the_active_sequence() {
        let rejection: Value = serde_json::from_str(
            r#"{"print":{"sequence_id":"7","command":"gcode_line","result":"fail","reason":"verification failed"}}"#,
        )
        .unwrap();
        let active =
            command_correlation(br#"{"print":{"sequence_id":"7","command":"gcode_line"}}"#);
        let other =
            command_correlation(br#"{"print":{"sequence_id":"other","command":"gcode_line"}}"#);
        assert!(matches!(
            command_rejection(&rejection, active.as_ref()),
            Err(Error::UnsignedCommand)
        ));
        assert!(command_rejection(&rejection, other.as_ref()).is_ok());
    }

    #[test]
    fn command_rejections_select_the_envelope_with_the_active_sequence() {
        let report = json!({
            "print": {"sequence_id": "unrelated", "gcode_state": "IDLE"},
            "system": {
                "sequence_id": "active",
                "command": "ledctrl",
                "result": "fail",
                "reason": "verification failed"
            }
        });

        let active =
            command_correlation(br#"{"system":{"sequence_id":"active","command":"ledctrl"}}"#);
        let missing =
            command_correlation(br#"{"system":{"sequence_id":"missing","command":"ledctrl"}}"#);
        assert!(matches!(
            command_rejection(&report, active.as_ref()),
            Err(Error::UnsignedCommand)
        ));
        assert!(report_matches_command(&report, active.as_ref()));
        assert!(!report_matches_command(&report, missing.as_ref()));
    }

    #[test]
    fn command_acknowledgements_are_scoped_to_the_active_sequence() {
        let stale_status: Value =
            serde_json::from_str(r#"{"print":{"sequence_id":"previous","gcode_state":"IDLE"}}"#)
                .unwrap();
        let acknowledgement: Value = serde_json::from_str(
            r#"{"print":{"sequence_id":"current","command":"gcode_line","result":"success"}}"#,
        )
        .unwrap();
        let active =
            command_correlation(br#"{"print":{"sequence_id":"current","command":"gcode_line"}}"#);
        assert!(!report_matches_command(&stale_status, active.as_ref()));
        assert!(report_matches_command(&acknowledgement, active.as_ref()));
        let wrong_command =
            json!({"print":{"sequence_id":"current","command":"print_speed","result":"success"}});
        assert!(!report_matches_command(&wrong_command, active.as_ref()));
    }

    #[test]
    fn partial_packets_stay_buffered_until_the_rest_arrives() {
        let mut packet = vec![0x30];
        mqtt_remaining_length(&mut packet, 300).unwrap();
        packet.extend_from_slice(&[7; 300]);

        // A read timeout can land anywhere, so every split must be resumable.
        for split in [1, 2, 3, 10, packet.len() - 1] {
            let mut buffer = packet[..split].to_vec();
            assert!(take_mqtt_packet(&mut buffer).unwrap().is_none(), "{split}");
            buffer.extend_from_slice(&packet[split..]);
            let taken = take_mqtt_packet(&mut buffer).unwrap().unwrap();
            assert_eq!(taken.kind, 0x30);
            assert_eq!(taken.payload.len(), 300);
            assert!(buffer.is_empty());
        }
    }

    #[test]
    fn maps_the_firmware_pause_state_and_rounds_reported_fan_speeds() {
        let status = parse_status(
            br#"{"print":{"gcode_state":"PAUSE","subtask_name":"cube.3mf","mc_percent":10,"cooling_fan_speed":"7","big_fan1_speed":15}}"#,
        )
        .unwrap();

        assert_eq!(status.state, PrinterState::Paused);
        assert!(status.job.is_some());
        assert_eq!(status.fans["partCooling"], 47);
        assert_eq!(status.fans["auxiliary"], 100);
    }

    #[test]
    fn a_user_cancelled_job_reads_as_idle_and_a_failed_one_as_an_error() {
        let resting = parse_status(include_bytes!(
            "../../../../fixtures/bambu/mqtt/h2c-user-cancel/report.json"
        ))
        .unwrap();
        assert_eq!(resting.state, PrinterState::Idle);
        assert!(resting.errors.is_empty());
        assert!(!resting.job_completed);
        let finished = parse_status(br#"{"print":{"gcode_state":"FINISH"}}"#).unwrap();
        assert_eq!(finished.state, PrinterState::Idle);
        assert!(finished.job_completed);

        for code in USER_CANCEL_CODES {
            let report = format!(r#"{{"print":{{"gcode_state":"FAILED","print_error":{code}}}}}"#);
            let cancelled = parse_status(report.as_bytes()).unwrap();
            assert_eq!(cancelled.state, PrinterState::Idle, "{code:08X}");
            assert!(cancelled.errors.is_empty(), "{code:08X}");
        }

        // A real print error outranks a cancel code left in `fail_reason`.
        let failed = parse_status(
            br#"{"print":{"gcode_state":"FAILED","print_error":50348032,"fail_reason":"50348044"}}"#,
        )
        .unwrap();
        assert_eq!(failed.state, PrinterState::Error);
        assert_eq!(failed.errors.len(), 1);
        assert_eq!(failed.errors[0].raw_code.as_deref(), Some("03004000"));
    }

    #[test]
    fn a_failed_job_with_nothing_to_report_reads_as_idle() {
        // Where P1 firmware rests: no print error, no `fail_reason` field.
        let resting = parse_status(include_bytes!(
            "../../../../fixtures/bambu/mqtt/p1p-failed-at-rest/report.json"
        ))
        .unwrap();
        assert_eq!(resting.state, PrinterState::Idle);
        assert!(resting.errors.is_empty());
        assert!(!resting.job_completed);

        for report in [
            r#"{"print":{"gcode_state":"FAILED"}}"#,
            r#"{"print":{"gcode_state":"FAILED","print_error":0,"fail_reason":"0"}}"#,
            r#"{"print":{"gcode_state":"FAILED","mc_print_error_code":"0","print_error":0}}"#,
        ] {
            let status = parse_status(report.as_bytes()).unwrap();
            assert_eq!(status.state, PrinterState::Idle, "{report}");
            assert!(status.errors.is_empty(), "{report}");
        }

        // An alert is listed whatever the job state; it does not turn the
        // ended job into a fault.
        let report = format!(
            r#"{{"print":{{"gcode_state":"FAILED","print_error":0,"hms":[{{"attr":{},"code":{}}}]}}}}"#,
            0x0300_0200, 0x0001_0001
        );
        let alerting = parse_status(report.as_bytes()).unwrap();
        assert_eq!(alerting.state, PrinterState::Idle);
        assert_eq!(alerting.errors.len(), 1);
        assert_eq!(
            alerting.errors[0].raw_code.as_deref(),
            Some("0300-0200-0001-0001")
        );

        // The reason for a failure outlives `print_error` in `fail_reason`.
        let reason = parse_status(
            br#"{"print":{"gcode_state":"FAILED","print_error":0,"fail_reason":"50348032"}}"#,
        )
        .unwrap();
        assert_eq!(reason.state, PrinterState::Error);
        assert_eq!(reason.errors.len(), 1);
        assert_eq!(reason.errors[0].raw_code.as_deref(), Some("03004000"));
        // Only the job at rest is judged by it, never a running one.
        let running = parse_status(
            br#"{"print":{"gcode_state":"RUNNING","print_error":0,"fail_reason":"50348032"}}"#,
        )
        .unwrap();
        assert_eq!(running.state, PrinterState::Printing);
        assert!(running.errors.is_empty());
    }

    #[test]
    fn a_print_error_that_follows_the_failed_state_turns_idle_into_an_error() {
        // The code can land one report after `gcode_state` goes FAILED.
        let before =
            parse_status(br#"{"print":{"gcode_state":"FAILED","print_error":0}}"#).unwrap();
        assert_eq!(before.state, PrinterState::Idle);
        assert!(!before.job_completed);

        let after =
            parse_status(br#"{"print":{"gcode_state":"FAILED","print_error":50348032}}"#).unwrap();
        assert_eq!(after.state, PrinterState::Error);
        assert_eq!(after.errors[0].raw_code.as_deref(), Some("03004000"));
    }

    #[test]
    fn storage_checks_require_consistent_capacity_and_presence() {
        let mut print = json!({"home_flag":-1066968680,"device":{"cam":{"tl_external_total_kb":60080896,"tl_external_free_kb":51692160}}});
        let external = external_storage(print.as_object().unwrap()).unwrap();
        assert_eq!(external.free, Some(51692160 * 1024));
        assert!(external.matches("udisk"));
        assert!(!external.matches("emmc"));
        print["home_flag"] = json!(0);
        assert!(external_storage(print.as_object().unwrap()).is_none());
        print["home_flag"] = json!(0x300);
        assert!(
            external_storage(print.as_object().unwrap())
                .unwrap()
                .read_only
        );
        print["device"]["storage"] = json!([]);
        assert!(external_storage(print.as_object().unwrap()).is_none());
        print["device"]["storage"] = json!([{"name":"usb"}]);
        print["device"]["cam"]["tl_external_free_kb"] = json!(70000000);
        let usb = external_storage(print.as_object().unwrap()).unwrap();
        assert_eq!(usb.free, None);
        assert!(!usb.matches("sdcard"));
        assert!(matches!(
            validate_storage(false, None, 10),
            Err(Error::ReadOnlyStorage)
        ));
        assert!(matches!(
            validate_storage(true, Some(9), 10),
            Err(Error::InsufficientStorage)
        ));
        assert!(validate_storage(true, Some(10), 10).is_ok());
        assert!(validate_storage(true, None, 10).is_ok());
    }

    #[test]
    fn starts_project_files_from_the_printer_sd_card() {
        let payload: Value = serde_json::from_str(
            &job_start_payload(
                "sdcard",
                "/models/cube.3mf",
                false,
                JobStartOptions::default(),
            )
            .unwrap(),
        )
        .unwrap();

        assert_eq!(payload["print"]["command"], "project_file");
        assert_eq!(payload["print"]["url"], "file:///sdcard/models/cube.3mf");
        assert_eq!(payload["print"]["param"], "Metadata/plate_1.gcode");
    }

    #[test]
    fn serializes_typed_ams_and_multi_extruder_print_options() {
        let options = JobStartOptions {
            plate: Some(2),
            display_name: Some("Customer dual part".into()),
            bed_type: Some("textured_plate".into()),
            flow_calibration: true,
            timelapse: true,
            use_ams: true,
            ams_mapping: vec![0, 3, -1],
            ams_mapping2: vec![
                AmsSlot {
                    ams_id: 0,
                    slot_id: 0,
                },
                AmsSlot {
                    ams_id: 0,
                    slot_id: 3,
                },
                AmsSlot::UNUSED,
            ],
            nozzle_mapping: vec![0, 1],
            nozzle_offset_calibration: true,
            ..Default::default()
        };
        let payload: Value = serde_json::from_str(
            &job_start_payload("emmc", "/models/dual.3mf", true, options).unwrap(),
        )
        .unwrap();

        assert_eq!(payload["print"]["param"], "Metadata/plate_2.gcode");
        assert_eq!(payload["print"]["subtask_name"], "Customer dual part");
        assert_eq!(payload["print"]["bed_type"], "textured_plate");
        assert_eq!(payload["print"]["flow_cali"], true);
        assert_eq!(payload["print"]["timelapse"], true);
        assert_eq!(payload["print"]["use_ams"], true);
        assert_eq!(payload["print"]["ams_mapping"], json!([0, 3, -1]));
        assert_eq!(
            payload["print"]["ams_mapping2"],
            json!([
                {"ams_id": 0, "slot_id": 0},
                {"ams_id": 0, "slot_id": 3},
                {"ams_id": 255, "slot_id": 255},
            ])
        );
        assert_eq!(payload["print"]["nozzle_mapping"], json!([0, 1]));
        assert_eq!(payload["print"]["nozzle_offset_cali"], 1);
        assert_eq!(payload["print"]["url"], "brtc://emmc/models/dual.3mf");
    }

    #[test]
    fn calibration_integers_follow_their_booleans() {
        let evidence: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/project-file-calibration-flags/project_file.json"
        ))
        .unwrap();
        for (case, enabled) in [("on", true), ("off", false)] {
            let options = JobStartOptions {
                skip_leveling: !enabled,
                flow_calibration: enabled,
                ..Default::default()
            };
            let payload: Value = serde_json::from_str(
                &job_start_payload("sdcard", "/part.3mf", false, options).unwrap(),
            )
            .unwrap();
            for (key, expected) in evidence[case]["print"].as_object().unwrap() {
                assert_eq!(&payload["print"][key], expected, "{case}: {key}");
            }
        }
    }

    #[test]
    fn maps_project_filaments_as_the_evidenced_project_file_does() {
        let evidence: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/project-file-ams-mapping/project_file.json"
        ))
        .unwrap();
        let requirement = |index, identity: &str| crate::bambu::FilamentRequirement {
            index,
            tray_info_id: Some(identity.into()),
            ..Default::default()
        };
        let unit = |id, slot, tray_index, identity: &str| AmsUnit {
            id,
            trays: vec![AmsTray {
                slot,
                tray_index: Some(tray_index),
                tray_info_id: Some(identity.into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mapping = crate::bambu::reconcile_filaments(
            &crate::bambu::PlateManifest {
                project_filament_count: Some(4),
                filaments: vec![
                    requirement(0, "GFA00"),
                    requirement(2, "GFG00"),
                    requirement(3, "GFL99"),
                ],
                ..Default::default()
            },
            &AmsData {
                active_filament: None,
                units: vec![
                    unit(1, 1, 5, "GFA00"),
                    unit(128, 0, 128, "GFG00"),
                    unit(255, 0, 255, "GFL99"),
                ],
            },
        );
        let options = JobStartOptions {
            use_ams: mapping.use_ams,
            ams_mapping: mapping.ams_mapping,
            ams_mapping2: mapping.ams_mapping2,
            ..Default::default()
        };
        let payload: Value = serde_json::from_str(
            &job_start_payload("sdcard", "/part.3mf", false, options).unwrap(),
        )
        .unwrap();

        for (key, expected) in evidence["print"].as_object().unwrap() {
            assert_eq!(&payload["print"][key], expected, "{key}");
        }
    }

    #[test]
    fn parses_explicit_and_model_default_storage_locations() {
        assert_eq!(
            storage_location(StorageTransport::Ftps, "sdcard:/models/cube.3mf").unwrap(),
            ("sdcard", "/models/cube.3mf".into())
        );

        assert_eq!(
            storage_location(StorageTransport::Tunnel6000, "/cube.3mf").unwrap(),
            ("emmc", "/cube.3mf".into())
        );
        assert_eq!(
            storage_location(StorageTransport::Tunnel6000, "usb:/cube.3mf").unwrap(),
            ("udisk", "/cube.3mf".into())
        );
        assert_eq!(job_file_url("root", "/cube.3mf", false), "ftp://cube.3mf");
        assert_eq!(
            job_file_url("udisk", "/cube.3mf", false),
            "file:///usb/cube.3mf"
        );
        assert_eq!(
            job_file_url("udisk", "/cube.3mf", true),
            "brtc://udisk/cube.3mf"
        );
    }

    #[test]
    fn builds_staged_print_destinations_without_changing_the_filename() {
        assert_eq!(
            destination_path("sdcard:/cache", "customer_part.gcode.3mf").unwrap(),
            "sdcard:/cache/customer_part.gcode.3mf"
        );
        assert_eq!(
            destination_path("emmc:", "customer_part.gcode.3mf").unwrap(),
            "emmc:customer_part.gcode.3mf"
        );
        assert!(destination_path("sdcard:/cache", "../part.3mf").is_err());
    }

    #[test]
    fn storage_fallback_never_masks_security_or_collision_failures() {
        assert!(storage_fallback_allowed(&Error::Connection));
        assert!(storage_fallback_allowed(&Error::Timeout));
        assert!(!storage_fallback_allowed(&Error::Authentication));
        assert!(!storage_fallback_allowed(&Error::Pin(
            TlsPinError::Mismatch
        )));
        assert!(!storage_fallback_allowed(&Error::FileAlreadyExists));
        assert!(!storage_fallback_allowed(&Error::FileServiceBusy));
    }

    #[test]
    fn signing_required_blocks_before_file_or_network_work() {
        let profile = Profile::new("192.0.2.1", "SN001", true).unwrap();
        let client = Client::new(profile);
        let capabilities = RuntimeCapabilities {
            authorization: AuthorizationMode::SigningRequired,
            ..Default::default()
        };
        *client.capabilities.lock().unwrap() = Some(capabilities);

        assert!(matches!(
            client.upload_file(
                None,
                None,
                Path::new("/path/that/does/not/exist"),
                "sdcard:/part.3mf",
                false
            ),
            Err(Error::AuthorizationRequired(MutationClass::FileWrite))
        ));
        assert!(matches!(
            client.job_start(None, None, "sdcard:/part.3mf", JobStartOptions::default()),
            Err(Error::AuthorizationRequired(MutationClass::PrintStart))
        ));
    }

    #[test]
    fn rejects_inconsistent_or_model_incompatible_print_options() {
        let p1 = Profile::new("printer.local", "SN001", true)
            .unwrap()
            .with_model("P1S");
        assert!(
            validate_job_options(
                &p1,
                &JobStartOptions {
                    ams_mapping: vec![0],
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            validate_job_options(
                &p1,
                &JobStartOptions {
                    nozzle_mapping: vec![0, 1],
                    ..Default::default()
                }
            )
            .is_err()
        );

        for (filaments, accepted) in [(32, true), (33, false)] {
            assert_eq!(
                validate_job_options(
                    &p1,
                    &JobStartOptions {
                        use_ams: true,
                        ams_mapping: vec![-1; filaments],
                        ..Default::default()
                    }
                )
                .is_ok(),
                accepted
            );
        }
        assert!(
            validate_job_options(
                &p1,
                &JobStartOptions {
                    use_ams: true,
                    ams_mapping: vec![0, 1],
                    ams_mapping2: vec![AmsSlot::UNUSED],
                    ..Default::default()
                }
            )
            .is_err()
        );
        let mut holder_only = JobStartOptions {
            ams_mapping: vec![-1],
            ams_mapping2: vec![AmsSlot {
                ams_id: 254,
                slot_id: 0,
            }],
            ..Default::default()
        };
        assert!(validate_job_options(&p1, &holder_only).is_ok());
        address_spool_holder(&p1, &mut holder_only);
        assert_eq!(holder_only.ams_mapping2[0].ams_id, 255);
        holder_only.ams_mapping = vec![254];
        assert!(validate_job_options(&p1, &holder_only).is_err());

        let h2d = Profile::new("printer.local", "SN001", true)
            .unwrap()
            .with_model("H2D");
        assert!(
            validate_job_options(
                &h2d,
                &JobStartOptions {
                    nozzle_mapping: vec![0, 1],
                    ..Default::default()
                }
            )
            .is_ok()
        );
        let mut left_holder = JobStartOptions {
            ams_mapping: vec![-1],
            ams_mapping2: vec![AmsSlot {
                ams_id: 254,
                slot_id: 0,
            }],
            ..Default::default()
        };
        address_spool_holder(&h2d, &mut left_holder);
        assert_eq!(left_holder.ams_mapping2[0].ams_id, 254);
    }

    #[test]
    fn builds_chamber_ledctrl_payload_and_acknowledges_reported_state() {
        let payload: Value =
            serde_json::from_str(&ledctrl_payload("chamber_light", LightState::On)).unwrap();
        let command = &payload["system"];
        assert!(
            command["sequence_id"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        );
        assert_eq!(command["command"], "ledctrl");
        assert_eq!(command["led_node"], "chamber_light");
        assert_eq!(command["led_mode"], "on");
        assert_eq!(command["led_on_time"], 500);
        assert_eq!(command["led_off_time"], 500);
        assert_eq!(command["loop_times"], 1);
        assert_eq!(command["interval_time"], 1000);

        let top_level = serde_json::json!({
            "lights_report": [{"node": "chamber_light", "mode": "on"}]
        });
        let nested = serde_json::json!({
            "print": {"lights_report": [{"node": "chamber_light", "mode": "off"}]}
        });
        assert!(light_state_is(&top_level, "chamber_light", LightState::On));
        assert!(light_state_is(&nested, "chamber_light", LightState::Off));
        assert!(!light_state_is(&nested, "chamber_light", LightState::On));

        let full_without_chamber = serde_json::json!({
            "print": {"gcode_state": "IDLE"},
            "lights_report": [{"node": "work_light", "mode": "on"}]
        });
        let delta_without_chamber = serde_json::json!({
            "lights_report": [{"node": "work_light", "mode": "on"}]
        });
        assert!(light_unsupported_on_model(
            &full_without_chamber,
            "chamber_light"
        ));
        assert!(!light_unsupported_on_model(
            &delta_without_chamber,
            "chamber_light"
        ));
    }

    #[test]
    fn builds_h2_item_control_payloads_with_bambu_indices() {
        assert_eq!(modern_fan_index("parts"), Some(1));
        assert_eq!(modern_fan_index("auxiliarySecondary"), Some(10));
        assert_eq!(modern_fan_index("partCooling"), None);
        let evidence: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/set-fan-percent/command.json"
        ))
        .unwrap();
        let mut fan: Value = serde_json::from_str(&set_fan_payload(1, 50)).unwrap();
        fan["print"]["sequence_id"] = evidence["print"]["sequence_id"].clone();
        assert_eq!(fan, evidence);

        assert_eq!(nozzle_index("nozzleRight"), Some(0));
        assert_eq!(nozzle_index("nozzleLeft"), Some(1));
        assert_eq!(nozzle_index("nozzle7"), Some(7));
        assert_eq!(nozzle_index("nozzle"), None);
        let nozzle: Value =
            serde_json::from_str(&set_nozzle_temperature_payload(1, 235.0)).unwrap();
        assert_eq!(nozzle["print"]["command"], "set_nozzle_temp");
        assert_eq!(nozzle["print"]["extruder_index"], 1);
        assert_eq!(nozzle["print"]["target_temp"], 235);
    }

    #[test]
    fn jogs_run_inside_the_manufacturer_soft_endstop_and_reference_mode_guards() {
        assert_eq!(
            jog_gcode("X1.000 Z-2.500 F1500"),
            "M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 X1.000 Z-2.500 F1500\nM1002 pop_ref_mode\nM211 R"
        );
    }

    #[test]
    fn verifies_mqtt_credentials_then_uses_the_pinned_transport_for_status() {
        let (host, port, credentials, server) = mqtt_server();
        let profile = Profile::with_timeout(host, "SN001", false, Duration::from_secs(2)).unwrap();
        let connector = tls_connector().unwrap();

        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, fingerprint) =
            open_tls(&connector, &profile, port, None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.disconnect();

        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) = open_tls(
            &connector,
            &profile,
            port,
            Some(&fingerprint),
            true,
            deadline,
        )
        .unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let report = mqtt
            .exchange(pushall_payload(next_sequence()), is_full_report)
            .unwrap();
        mqtt.disconnect();
        let status = parse_status(&report).unwrap();

        server.join().unwrap();
        assert_eq!(credentials.recv().unwrap(), "access-code");
        assert_eq!(credentials.recv().unwrap(), "access-code");
        assert_eq!(status.state, PrinterState::Idle);
        assert!(is_valid_tls_fingerprint(&fingerprint));
    }

    #[test]
    fn fresh_status_accepts_a_firmware_sequence_that_differs_from_the_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            let publish = read_test_packet(&mut stream);
            let request = mqtt_publish_payload(publish.kind, &publish.payload).unwrap();
            assert!(is_pushall_payload(&request));
            assert_ne!(
                payload_sequence_id(&request).as_deref(),
                Some("firmware-sequence")
            );
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "sequence_id": "firmware-sequence",
                    "gcode_state": "IDLE",
                    "mc_percent": 0
                }}),
            );
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let report = mqtt
            .exchange(pushall_payload(next_sequence()), is_full_report)
            .unwrap();

        server.join().unwrap();
        assert_eq!(parse_status(&report).unwrap().state, PrinterState::Idle);
    }

    #[test]
    fn status_deltas_retain_omitted_fields_and_replace_present_arrays() {
        let mut status = json!({"print": {
            "command": "push_status",
            "msg": 0,
            "gcode_state": "PRINTING",
            "mc_percent": 40,
            "nozzle_temper": 220,
            "device": {"extruder": {"info": [{"id": 0}, {"id": 1}]}},
            "hms": [{"attr": 3, "code": 1}]
        }});
        let delta = json!({"print": {
            "command": "push_status",
            "msg": 1,
            "mc_percent": 41,
            "device": {"extruder": {"state": "ready"}},
            "hms": []
        }});

        assert_eq!(status_report_kind(&status), Some(StatusReportKind::Full));
        assert_eq!(status_report_kind(&delta), Some(StatusReportKind::Delta));
        merge_status_delta(&mut status, &delta);

        assert_eq!(status["print"]["gcode_state"], "PRINTING");
        assert_eq!(status["print"]["nozzle_temper"], 220);
        assert_eq!(status["print"]["mc_percent"], 41);
        assert_eq!(
            status["print"]["device"]["extruder"]["info"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(status["print"]["device"]["extruder"]["state"], "ready");
        assert!(status["print"]["hms"].as_array().unwrap().is_empty());
    }

    #[test]
    fn start_waits_through_preparation_and_never_resends_the_job() {
        for end in ["FAILED", "RUNNING"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let acceptor = test_acceptor();
            let server = thread::spawn(move || {
                let (socket, _) = listener.accept().unwrap();
                let mut stream = acceptor.accept(socket).unwrap();
                let request = read_test_packet(&mut stream);
                let value: Value = serde_json::from_slice(
                    &mqtt_publish_payload(request.kind, &request.payload).unwrap(),
                )
                .unwrap();
                let refresh = read_test_packet(&mut stream);
                assert!(is_pushall_payload(
                    &mqtt_publish_payload(refresh.kind, &refresh.payload).unwrap()
                ));
                write_test_report(
                    &mut stream,
                    &json!({"print":{"sequence_id":value["print"]["sequence_id"],"command":"project_file","result":"success"}}),
                );
                for state in ["PREPARE", "SLICING", end] {
                    write_test_report(
                        &mut stream,
                        &json!({"print":{"command":"push_status","gcode_state":state,"msg":0}}),
                    );
                }
            });
            let profile = Profile::with_timeout(
                address.ip().to_string(),
                "SN001",
                true,
                Duration::from_secs(2),
            )
            .unwrap();
            let deadline = deadline_after(profile.timeout()).unwrap();
            let (stream, _) = open_tls(
                &tls_connector().unwrap(),
                &profile,
                address.port(),
                None,
                false,
                deadline,
            )
            .unwrap();
            let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
            let payload =
                job_start_payload("sdcard", "/probe.3mf", false, JobStartOptions::default())
                    .unwrap();
            let result = mqtt.exchange(payload, print_started);
            server.join().unwrap();
            if end == "FAILED" {
                assert!(matches!(result, Err(Error::StartAborted)));
            } else {
                let value: Value = serde_json::from_slice(&result.unwrap()).unwrap();
                assert_eq!(reported_job_state(&value), Some("RUNNING"));
            }
        }
    }

    #[test]
    fn freshest_transport_source_wins_status_arbitration() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let (release_tx, release_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();
            release_rx.recv().unwrap();
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let observed = Instant::now();
        assert!(mqtt.accumulate_status_from_at(
            StatusTransport::Lan,
            &json!({"print": {"msg": 0, "gcode_state": "PRINTING", "mc_percent": 10}}),
            observed,
        ));
        assert!(mqtt.accumulate_status_from_at(
            StatusTransport::Cloud,
            &json!({"print": {"msg": 0, "gcode_state": "PRINTING", "mc_percent": 80}}),
            observed + Duration::from_secs(2),
        ));
        assert!(mqtt.accumulate_status_from_at(
            StatusTransport::Lan,
            &json!({"print": {"msg": 1, "mc_percent": 11}}),
            observed + Duration::from_secs(1),
        ));
        let cloud = parse_status(&mqtt.status_snapshot().unwrap()).unwrap();
        assert_eq!(cloud.progress.unwrap().percent, 80);
        assert_eq!(
            cloud
                .extensions
                .bambu_lan
                .unwrap()
                .status_transport
                .as_deref(),
            Some("cloud")
        );

        assert!(mqtt.accumulate_status_from_at(
            StatusTransport::Lan,
            &json!({"print": {"msg": 1, "mc_percent": 12}}),
            observed + Duration::from_secs(3),
        ));
        let lan = parse_status(&mqtt.status_snapshot().unwrap()).unwrap();
        assert_eq!(lan.progress.unwrap().percent, 12);
        assert_eq!(
            lan.extensions
                .bambu_lan
                .unwrap()
                .status_transport
                .as_deref(),
            Some("lan")
        );

        release_tx.send(()).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn quiet_status_stream_uses_staged_recovery_and_periodic_full_refresh() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            let pushall = read_test_packet(&mut stream);
            let pushall = mqtt_publish_payload(pushall.kind, &pushall.payload).unwrap();
            assert!(is_pushall_payload(&pushall));

            let start = read_test_packet(&mut stream);
            let start = mqtt_publish_payload(start.kind, &start.payload).unwrap();
            let start: Value = serde_json::from_slice(&start).unwrap();
            assert_eq!(start["pushing"]["command"], "start");

            let refresh = read_test_packet(&mut stream);
            let refresh = mqtt_publish_payload(refresh.kind, &refresh.payload).unwrap();
            assert!(is_pushall_payload(&refresh));
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        mqtt.accumulate_status(&json!({"print": {
            "command": "push_status",
            "msg": 0,
            "gcode_state": "IDLE"
        }}));
        let invalid_delta = json!({"print": {
            "command": "push_status",
            "msg": 1,
            "gcode_state": []
        }});
        for _ in 0..STATUS_DECODE_ERROR_BUDGET {
            assert!(!mqtt.accumulate_status(&invalid_delta));
            assert!(!mqtt.status_resync_required);
        }
        assert!(!mqtt.accumulate_status(&invalid_delta));
        assert!(mqtt.status_resync_required);
        assert_eq!(
            mqtt.status_document.as_ref().unwrap()["print"]["gcode_state"],
            "IDLE"
        );
        assert!(mqtt.accumulate_status(&json!({"print": {
            "command": "push_status",
            "msg": 0,
            "gcode_state": "IDLE"
        }})));
        assert_eq!(mqtt.status_decode_errors, 0);
        assert!(!mqtt.status_resync_required);
        mqtt.status_sources
            .get_mut(&StatusTransport::Lan)
            .unwrap()
            .observed_at = Instant::now() - Duration::from_secs(21);

        assert!(matches!(
            mqtt.poll_stream_status(pushall_payload(next_sequence()))
                .unwrap(),
            StreamPoll::Recovering
        ));

        mqtt.deadline = deadline_after(Duration::from_secs(2)).unwrap();
        let lan_status = mqtt.status_sources.get_mut(&StatusTransport::Lan).unwrap();
        lan_status.observed_at = Instant::now();
        lan_status.full_observed_at = Some(Instant::now() - Duration::from_secs(301));
        mqtt.last_pushall_at = Some(Instant::now() - Duration::from_secs(4));
        assert!(matches!(
            mqtt.poll_stream_status(pushall_payload(next_sequence()))
                .unwrap(),
            StreamPoll::Fresh(_)
        ));

        server.join().unwrap();
    }

    #[test]
    fn pending_command_does_not_publish_stale_telemetry_to_the_snapshot() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            let command = read_test_packet(&mut stream);
            let command = mqtt_publish_payload(command.kind, &command.payload).unwrap();
            let sequence = payload_sequence_id(&command).unwrap();
            let refresh = read_test_packet(&mut stream);
            assert!(is_pushall_payload(
                &mqtt_publish_payload(refresh.kind, &refresh.payload).unwrap()
            ));
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "command": "push_status",
                    "msg": 0,
                    "gcode_state": "PRINTING"
                }}),
            );
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "sequence_id": sequence,
                    "command": "pause",
                    "result": "success"
                }}),
            );
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "command": "push_status",
                    "msg": 1,
                    "gcode_state": "PAUSE"
                }}),
            );
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        mqtt.accumulate_status(&json!({"print": {
            "command": "push_status",
            "msg": 0,
            "gcode_state": "IDLE"
        }}));
        let command = json!({"print": {
            "sequence_id": next_sequence_id(),
            "command": "pause"
        }})
        .to_string();

        mqtt.exchange(command, |report| {
            report_state_is(report, &[PrinterState::Paused])
        })
        .unwrap();

        server.join().unwrap();
        assert_eq!(
            parse_status(&mqtt.status_snapshot().unwrap())
                .unwrap()
                .state,
            PrinterState::Paused
        );
    }

    /// Reports a running job until `stop` arrives, acknowledges it, then
    /// answers the next pushall with `after`.
    fn stop_broker(after: Value) -> (String, u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();
            let running = json!({"print": {"gcode_state": "RUNNING", "mc_percent": 40}});
            let mut stopped = false;
            loop {
                let packet = read_test_packet(&mut stream);
                if packet.kind >> 4 != 3 {
                    continue;
                }
                let payload = mqtt_publish_payload(packet.kind, &packet.payload).unwrap();
                if is_pushall_payload(&payload) {
                    write_test_report(&mut stream, if stopped { &after } else { &running });
                    if stopped {
                        return;
                    }
                    continue;
                }
                let value: Value = serde_json::from_slice(&payload).unwrap();
                assert_eq!(value["print"]["command"], "stop");
                write_test_report(
                    &mut stream,
                    &json!({"print": {
                        "sequence_id": value["print"]["sequence_id"],
                        "command": "stop", "result": "success"}}),
                );
                stopped = true;
            }
        });
        (address.ip().to_string(), address.port(), server)
    }

    #[test]
    fn cancel_is_confirmed_in_every_state_the_printer_settles_in() {
        for (after, state) in [
            (
                json!({"print": {"gcode_state": "IDLE"}}),
                PrinterState::Idle,
            ),
            (
                json!({"print": {"gcode_state": "FINISH"}}),
                PrinterState::Idle,
            ),
            (
                json!({"print": {"gcode_state": "FAILED", "print_error": 0}}),
                PrinterState::Idle,
            ),
            (
                json!({"print": {"gcode_state": "FAILED", "print_error": 0x0300_400C}}),
                PrinterState::Idle,
            ),
            // A stop during bed levelling can leave a real print error behind.
            (
                json!({"print": {"gcode_state": "FAILED", "print_error": 0x0300_4000}}),
                PrinterState::Error,
            ),
        ] {
            let (host, port, server) = stop_broker(after);
            let client = drying_test_client(port, host);

            let result = client.job_cancel(Some("access-code"), None).unwrap();

            server.join().unwrap();
            assert_eq!(result.state, state);
        }
    }

    #[test]
    fn runtime_capabilities_combine_version_query_and_live_firmware_facts() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            let pushall = read_test_packet(&mut stream);
            assert!(is_pushall_payload(
                &mqtt_publish_payload(pushall.kind, &pushall.payload).unwrap()
            ));
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "command": "push_status",
                    "msg": 0,
                    "gcode_state": "IDLE",
                    "support_mqtt_alive": true,
                    "support_send_to_sd": true,
                    "support_flow_calibration": true,
                    "support_timelapse": false,
                    "support_ams_humidity": true,
                    "support_bed_leveling": 2,
                    "nozzle_temp_range": [0, 350],
                    "bed_temp_range": [0, 120],
                    "fun2": "20000",
                    "ams": {"ams": []},
                    "device": {"extruder": {"state": 2, "info": [{"id": 0}, {"id": 1}]}}
                }}),
            );

            let get_version = read_test_packet(&mut stream);
            let get_version = mqtt_publish_payload(get_version.kind, &get_version.payload).unwrap();
            let get_version: Value = serde_json::from_slice(&get_version).unwrap();
            assert_eq!(get_version["info"]["command"], "get_version");
            write_test_report(
                &mut stream,
                &json!({"info": {
                    "command": "get_version",
                    "module": [{"name": "ota", "sw_ver": "01.02.03.04"}]
                }}),
            );
            thread::sleep(Duration::from_millis(100));
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        mqtt.exchange(pushall_payload(next_sequence()), is_full_report)
            .unwrap();
        let version = mqtt.query_version().unwrap();
        let capabilities = refine_runtime_capabilities(
            profile.default_capabilities(),
            profile.serial(),
            profile.model(),
            mqtt.status_document.as_ref(),
            Some(&version),
        );

        server.join().unwrap();
        assert_eq!(capabilities.extruder_count, Some(2));
        assert_eq!(capabilities.ams_supported, Some(true));
        assert_eq!(capabilities.mqtt_alive_supported, Some(true));
        assert_eq!(capabilities.send_to_storage_supported, Some(true));
        assert_eq!(capabilities.flow_calibration_supported, Some(true));
        assert_eq!(capabilities.timelapse_supported, Some(false));
        assert_eq!(capabilities.ams_humidity_supported, Some(true));
        assert_eq!(
            capabilities.bed_leveling,
            BedLevelingSupport::AutomaticOrToggle
        );
        assert_eq!(capabilities.nozzle_temperature_range, Some([0, 350]));
        assert_eq!(capabilities.bed_temperature_range, Some([0, 120]));
        assert_eq!(
            capabilities.firmware_version.as_deref(),
            Some("01.02.03.04")
        );
        assert_eq!(capabilities.storage_transport, StorageTransport::Tunnel6000);
        assert!(capabilities.storage_volumes.contains(&StorageVolume::Emmc));
    }

    fn version_info(modules: Value) -> Value {
        json!({"command": "get_version", "result": "success", "module": modules})
    }

    #[test]
    fn model_defaults_fill_controls_without_becoming_live_observations() {
        let client = Client::new(Profile::new("printer.local", "22E00000000000", true).unwrap());
        let report = br#"{"print":{"gcode_state":"IDLE","nozzle_temper":200,"bed_temper":60,"big_fan1_speed":3,"big_fan2_speed":4}}"#;
        client.observe_runtime_status(report);
        let status = client.parse_status(report).unwrap();
        assert_eq!(
            status.controls.temperatures["nozzle"].maximum_celsius,
            Some(300.0)
        );
        assert_eq!(
            status.controls.temperatures["bed"].maximum_celsius,
            Some(110.0)
        );
        assert!(status.controls.fans.contains_key("auxiliary"));
        assert!(status.controls.fans.contains_key("chamber"));
        let capabilities = client.effective_capabilities();
        assert!(capabilities.model_defaults.is_some());
        assert!(
            !capabilities
                .observations
                .values
                .contains_key("support_aux_fan")
        );
        let raw: Value = serde_json::from_slice(report).unwrap();
        assert!(fan_speed_matches(&raw, "auxiliary", 20, &capabilities));
        assert!(raw["print"].get("support_aux_fan").is_none());

        client.observe_runtime_status(br#"{"print":{"gcode_state":"IDLE","support_aux_fan":false,"support_chamber_fan":false,"support_ams_humidity":false,"nozzle_temp_range":[0,280]}}"#);
        let status = client.parse_status(report).unwrap();
        assert!(!status.controls.fans.contains_key("auxiliary"));
        assert!(!status.controls.fans.contains_key("chamber"));
        assert_eq!(
            status.controls.temperatures["nozzle"].maximum_celsius,
            Some(280.0)
        );
        assert_eq!(
            client.effective_capabilities().ams_humidity_supported,
            Some(false)
        );
        assert!(!fan_speed_matches(
            &raw,
            "auxiliary",
            20,
            &client.effective_capabilities()
        ));
        assert!(
            RuntimeCapabilities::for_model("P2 future")
                .model_defaults
                .is_none()
        );
        assert!(
            RuntimeCapabilities::for_model("X1C")
                .model_defaults
                .is_none()
        );
    }

    /// The reported bug: a profile added without `--model` canonicalized to
    /// `unknown` forever, because the defaults were derived once from the
    /// empty configured string and the live refine never revisited them.
    #[test]
    fn detects_the_model_from_live_version_info_when_the_profile_says_nothing() {
        let capabilities = refine_runtime_capabilities(
            RuntimeCapabilities::for_model(""),
            "094SANITIZED0001",
            "",
            None,
            Some(&version_info(json!([
                {"name":"ota","product_name":"Bambu Lab H2D","sw_ver":"01.02.00.00"}
            ]))),
        );
        assert_eq!(capabilities.identity.canonical, CanonicalModel::H2D);
        assert_eq!(capabilities.model_family, ModelFamily::H2);
        assert_eq!(capabilities.model_source, ModelSource::VersionProductName);
        assert_eq!(capabilities.storage_transport, StorageTransport::Tunnel6000);
        assert_eq!(capabilities.camera, CameraTransport::RtspsH264);
        assert_eq!(capabilities.extruder_count, Some(2));
        assert_eq!(capabilities.ams_supported, Some(true));
        assert_eq!(
            capabilities.firmware_version.as_deref(),
            Some("01.02.00.00")
        );
    }

    #[test]
    fn detects_from_the_serial_before_any_version_query() {
        let capabilities = refine_runtime_capabilities(
            RuntimeCapabilities::for_model(""),
            "01P00000000000",
            "",
            None,
            None,
        );
        assert_eq!(capabilities.identity.canonical, CanonicalModel::P1S);
        assert_eq!(capabilities.model_source, ModelSource::SerialPrefix);
        assert_eq!(capabilities.storage_transport, StorageTransport::Ftps);
        // Detection re-derives the exact-model default from the vendor profile.
        assert_eq!(capabilities.camera, CameraTransport::MjpegTls);
    }

    #[test]
    fn live_observations_still_outrank_the_re_derived_defaults() {
        let capabilities = refine_runtime_capabilities(
            RuntimeCapabilities::for_model(""),
            "01P00000000000",
            "",
            Some(&json!({"print": {
                "command": "push_status",
                "msg": 0,
                "device": {"extruder": {"state": 2, "info": [{"id": 0}, {"id": 1}]}},
                "support_bed_leveling": 2,
                "nozzle_temp_range": [0, 320]
            }})),
            None,
        );
        assert_eq!(capabilities.identity.canonical, CanonicalModel::P1S);
        assert_eq!(capabilities.extruder_count, Some(2));
        assert_eq!(
            capabilities.bed_leveling,
            BedLevelingSupport::AutomaticOrToggle
        );
        assert_eq!(capabilities.nozzle_temperature_range, Some([0, 320]));
    }

    #[test]
    fn a_stale_configured_model_is_overridden_and_recorded() {
        let capabilities = refine_runtime_capabilities(
            RuntimeCapabilities::for_model("X1C"),
            "030SANITIZED0001",
            "X1C",
            None,
            Some(&version_info(json!([
                {"name":"ams_f1/0","product_name":"AMS Lite (1)"},
                {"name":"ota","product_name":"Bambu Lab A1 mini","sw_ver":"01.05.00.00"}
            ]))),
        );
        assert_eq!(capabilities.identity.canonical, CanonicalModel::A1Mini);
        assert_eq!(capabilities.model_family, ModelFamily::A1);
        assert_eq!(capabilities.camera, CameraTransport::MjpegTls);
        assert_eq!(
            capabilities.model_conflicts,
            [ModelConflict {
                source: ModelSource::Configured,
                canonical: CanonicalModel::X1Carbon,
            }]
        );
    }

    #[test]
    fn an_unknown_printer_keeps_conservative_defaults() {
        let capabilities = refine_runtime_capabilities(
            RuntimeCapabilities::for_model(""),
            "ZZZ00000000000",
            "",
            None,
            Some(&version_info(json!([
                {"name":"ota","sw_ver":"09.00.00.00"}
            ]))),
        );
        assert_eq!(capabilities.identity.canonical, CanonicalModel::Unknown);
        assert_eq!(capabilities.camera, CameraTransport::Unknown);
        assert_eq!(capabilities.storage_transport, StorageTransport::Unknown);
        assert!(capabilities.storage_volumes.is_empty());
        assert_eq!(capabilities.ams_supported, None);
        // Still inventoried and operable.
        assert_eq!(
            capabilities.firmware_version.as_deref(),
            Some("09.00.00.00")
        );
    }

    /// Detection replaces the capability set, so anything already merged from
    /// an earlier status report has to survive it.
    #[test]
    fn detection_does_not_discard_observations_already_merged() {
        let baseline = refine_runtime_capabilities(
            RuntimeCapabilities::for_model(""),
            "",
            "",
            Some(
                &json!({"print": {"command": "push_status", "msg": 0, "support_timelapse": false}}),
            ),
            None,
        );
        assert_eq!(baseline.identity.canonical, CanonicalModel::Unknown);
        assert!(
            baseline
                .observations
                .values
                .contains_key("support_timelapse")
        );

        let capabilities = refine_runtime_capabilities(
            baseline,
            "22E00000000000",
            "",
            None,
            Some(&version_info(json!([
                {"name":"ota","product_name":"Bambu Lab P2S"}
            ]))),
        );
        assert_eq!(capabilities.identity.canonical, CanonicalModel::P2S);
        assert_eq!(capabilities.timelapse_supported, Some(false));
        assert!(
            capabilities
                .observations
                .values
                .contains_key("support_timelapse")
        );
    }

    /// `observe_runtime_status` refines the cached capabilities on every MQTT
    /// report and passes no `get_version`, so re-detection has to settle on
    /// the same identity. If it did not, the rebuild would drop the firmware
    /// inventory that only the negotiate path can supply.
    #[test]
    fn re_detecting_on_every_status_report_is_stable() {
        let negotiated = refine_runtime_capabilities(
            RuntimeCapabilities::for_model("X1 Carbon"),
            "01P00000000000",
            "X1 Carbon",
            Some(&json!({"print": {"command": "push_status", "msg": 0}})),
            Some(&version_info(json!([
                {"name":"ota","product_name":"Bambu Lab P1S","sw_ver":"01.02.03.04"}
            ]))),
        );
        assert_eq!(negotiated.identity.canonical, CanonicalModel::P1S);
        assert_eq!(negotiated.model_source, ModelSource::VersionProductName);
        assert_eq!(negotiated.firmware.modules.len(), 1);

        let observed = refine_runtime_capabilities(
            negotiated.clone(),
            "01P00000000000",
            "X1 Carbon",
            Some(&json!({"print": {"command": "push_status", "msg": 1}})),
            None,
        );
        assert_eq!(observed.identity, negotiated.identity);
        assert_eq!(observed.model_source, negotiated.model_source);
        assert_eq!(observed.model_conflicts, negotiated.model_conflicts);
        assert_eq!(observed.firmware, negotiated.firmware);
    }

    /// `melt status --detailed` names the model, and a status exchange makes
    /// no `get_version` call, so the name has to come from the detection the
    /// status observation itself performs.
    /// The public catalogue is looked up per model, and it used to read only
    /// the model string the profile was typed with. A profile usually carries
    /// none, which made the lookup impossible for a printer the serial alone
    /// identifies.
    #[test]
    fn the_public_catalogue_looks_up_the_detected_model_not_the_typed_one() {
        let client = Client::new(Profile::new("printer.local", "01P00000000000", true).unwrap());
        assert_eq!(client.profile.model(), "");
        assert_eq!(client.detected_model(), CanonicalModel::P1S);

        // The printer's own report outranks the serial once anything has
        // exchanged with it.
        client.observe_runtime_status(
            br#"{"print":{"command":"push_status","msg":0,"sequence_id":"1"}}"#,
        );
        assert_eq!(client.detected_model(), CanonicalModel::P1S);
    }

    #[test]
    fn a_status_observation_is_enough_to_name_the_model() {
        let client = Client::new(Profile::new("printer.local", "01P00000000000", true).unwrap());
        assert_eq!(client.detected_model_name(), None);

        client.observe_runtime_status(
            br#"{"print":{"command":"push_status","msg":0,"sequence_id":"1"}}"#,
        );
        assert_eq!(
            client.detected_model_name().as_deref(),
            Some("Bambu Lab P1S")
        );
    }

    #[test]
    fn passive_firmware_check_reuses_the_accumulated_status_and_version() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let (release_tx, release_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();
            release_rx.recv().unwrap();
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        assert!(mqtt.accumulate_status(&json!({"print": {
            "command": "push_status",
            "msg": 0,
            "gcode_state": "IDLE",
            "upgrade_state": {"ota_new_version_number": "01.09.00.00"}
        }})));
        mqtt.device_info = Some(json!({
            "command": "get_version",
            "module": [{"name": "ota", "sw_ver": "01.08.00.00"}]
        }));
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Client::new(profile);
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });

        let report = client
            .firmware_update_status(Some("access-code"), None, false)
            .unwrap();

        release_tx.send(()).unwrap();
        server.join().unwrap();
        assert_eq!(report.availability, FirmwareUpdateAvailability::Available);
        assert_eq!(
            report.components[0].available_version.as_deref(),
            Some("01.09.00.00")
        );
    }

    #[test]
    fn dropping_an_authenticated_mqtt_session_sends_disconnect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0xe0);
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();

        drop(mqtt);
        server.join().unwrap();
    }

    #[test]
    fn poll_status_reuses_a_cached_session_instead_of_reconnecting() {
        // The server accepts one TCP connection and streams a full snapshot
        // followed by a delta. Neither poll should publish another pushall or
        // reconnect while that accumulated status remains fresh.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let acceptor = test_acceptor();
        let (release_tx, release_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            let connect = read_test_packet(&mut stream);
            assert_eq!(connect.kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            assert_eq!(subscribe.kind, 0x82);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "command": "push_status",
                    "msg": 0,
                    "gcode_state": "IDLE",
                    "mc_percent": 0,
                    "nozzle_temper": 25
                }}),
            );
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "command": "push_status",
                    "msg": 1,
                    "mc_percent": 1
                }}),
            );
            release_rx.recv().unwrap();
        });

        let profile = Profile::with_timeout(host, "SN001", true, Duration::from_secs(2)).unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) = open_tls(&connector, &profile, port, None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Client::new(profile);
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });
        let first = client
            .poll_status(Some("access-code"), None, Duration::from_secs(2))
            .unwrap();
        assert!(
            client.mqtt.lock().unwrap().is_some(),
            "a successful poll keeps the session cached"
        );
        let second = client
            .poll_status(Some("access-code"), None, Duration::from_secs(2))
            .unwrap();

        release_tx.send(()).unwrap();
        server.join().unwrap();
        assert_eq!(first.state, PrinterState::Idle);
        assert_eq!(second.state, PrinterState::Idle);
        assert_eq!(second.progress.unwrap().percent, 1);
        assert_eq!(
            second.temperatures.unwrap().nozzle.unwrap().current_celsius,
            25.0
        );
        let changed_access_code = client
            .profile
            .connection_identity(Some("different-access-code"), None);
        assert!(
            matching_cached_connection(&mut client.mqtt.lock().unwrap(), changed_access_code)
                .is_none(),
            "credentials changes must discard an authenticated cached session"
        );
    }

    #[test]
    fn background_service_drains_status_without_a_user_poll() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let (send_tx, send_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();
            send_rx.recv().unwrap();
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "command": "push_status",
                    "msg": 1,
                    "mc_percent": 12
                }}),
            );
            release_rx.recv().unwrap();
        });

        let profile = Profile::with_timeout(
            address.ip().to_string(),
            "SN001",
            true,
            Duration::from_secs(2),
        )
        .unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) =
            open_tls(&connector, &profile, address.port(), None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        mqtt.accumulate_status(&json!({"print": {
            "command": "push_status",
            "msg": 0,
            "gcode_state": "PRINTING",
            "mc_percent": 11
        }}));
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Client::new(profile);
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });

        send_tx.send(()).unwrap();
        let mut progress = None;
        for _ in 0..20 {
            assert!(client.service_cached_status(Duration::from_millis(50)));
            progress = client
                .mqtt
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|cached| cached.mqtt.status_snapshot().ok())
                .and_then(|snapshot| parse_status(&snapshot).ok())
                .and_then(|status| status.progress)
                .map(|progress| progress.percent);
            if progress == Some(12) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        release_tx.send(()).unwrap();
        server.join().unwrap();
        assert_eq!(progress, Some(12));
    }

    #[test]
    fn status_tracing_does_not_hold_the_cached_session_lock() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            let publish = read_test_packet(&mut stream);
            assert_eq!(publish.kind, 0x30);
            write_test_report(
                &mut stream,
                &json!({"print": {"msg": 0, "gcode_state": "IDLE", "mc_percent": 0}}),
            );
        });

        let (trace_started_tx, trace_started_rx) = mpsc::channel();
        let (trace_release_tx, trace_release_rx) = mpsc::channel();
        let tracer = Arc::new(BlockingResponseTracer {
            started: trace_started_tx,
            release: Mutex::new(trace_release_rx),
        });
        let profile = Profile::with_timeout(host, "SN001", true, Duration::from_secs(2))
            .unwrap()
            .with_tracer(tracer);
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) = open_tls(&connector, &profile, port, None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Arc::new(Client::new(profile));
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });

        let polling_client = client.clone();
        let poll = thread::spawn(move || {
            polling_client.poll_status(Some("access-code"), None, Duration::from_secs(2))
        });
        trace_started_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(
            client.mqtt.try_lock().is_ok(),
            "the response tracer must run after releasing the MQTT session lock"
        );
        trace_release_tx.send(()).unwrap();

        assert_eq!(poll.join().unwrap().unwrap().state, PrinterState::Idle);
        server.join().unwrap();
    }

    #[test]
    fn mqtt_lock_wait_is_bounded_by_the_status_deadline() {
        let profile =
            Profile::with_timeout("127.0.0.1", "SN001", true, Duration::from_millis(20)).unwrap();
        let client = Arc::new(Client::new(profile));
        let holder = client.clone();
        let (locked_tx, locked_rx) = mpsc::channel();
        let thread = thread::spawn(move || {
            let _guard = holder.mqtt.lock().unwrap();
            locked_tx.send(()).unwrap();
            thread::sleep(Duration::from_millis(100));
        });
        locked_rx.recv().unwrap();

        let started = Instant::now();
        let result = client.poll_status(Some("access-code"), None, Duration::from_millis(20));

        assert!(matches!(result, Err(Error::Timeout)));
        assert!(started.elapsed() < Duration::from_millis(80));
        thread.join().unwrap();
    }

    #[test]
    fn storage_transfers_are_serialized_per_printer_across_clients() {
        let timeout = Duration::from_millis(20);
        let first =
            Client::new(Profile::with_timeout("127.0.0.1", "ARB001", true, timeout).unwrap());
        let second =
            Client::new(Profile::with_timeout("printer.local", "arb001", true, timeout).unwrap());
        let other =
            Client::new(Profile::with_timeout("127.0.0.1", "ARB002", true, timeout).unwrap());
        assert!(Arc::ptr_eq(&first.storage_gate, &second.storage_gate));
        assert!(!Arc::ptr_eq(&first.storage_gate, &other.storage_gate));

        let first_transfer = first
            .lock_storage_until(deadline_after(timeout).unwrap())
            .unwrap();
        let started = Instant::now();
        assert!(matches!(
            second.lock_storage_until(deadline_after(timeout).unwrap()),
            Err(Error::Timeout)
        ));
        assert!(started.elapsed() < Duration::from_millis(80));
        let other_transfer = other
            .lock_storage_until(deadline_after(timeout).unwrap())
            .unwrap();

        drop(other_transfer);
        drop(first_transfer);
        assert!(
            second
                .lock_storage_until(deadline_after(timeout).unwrap())
                .is_ok()
        );
    }

    #[test]
    fn drying_start_validation_table() {
        let start = |temperature_c, hours| DryingRequest::Start {
            temperature_c,
            hours,
            filament: None,
        };
        // (ams_id, request, ok)
        let cases = [
            (0, start(45, 12), true),
            (0, start(65, 1), true),
            (0, start(66, 12), false),  // AMS 2 Pro max 65 °C
            (128, start(85, 24), true), // AMS HT max 85 °C
            (128, start(44, 12), false),
            (128, start(60, 0), false),
            (128, start(60, 25), false),
            (254, start(45, 1), false), // external spool has no heater
            (0, DryingRequest::Stop, true),
        ];
        for (ams_id, request, ok) in cases {
            assert_eq!(
                validate_drying_request(ams_id, &request).is_ok(),
                ok,
                "{ams_id} {request:?}"
            );
        }
    }

    #[test]
    fn drying_filament_falls_back_to_the_loaded_tray_then_pla() {
        let loaded = AmsUnit {
            trays: vec![AmsTray {
                filament_type: Some("PETG".into()),
                ..AmsTray::default()
            }],
            ..AmsUnit::default()
        };
        assert_eq!(drying_filament(None, &loaded).unwrap(), "PETG");
        assert_eq!(drying_filament(Some("abs"), &loaded).unwrap(), "ABS");
        assert_eq!(drying_filament(None, &AmsUnit::default()).unwrap(), "PLA");
        assert!(drying_filament(Some("PLA\"}"), &loaded).is_err());
        assert!(drying_filament(Some(&"X".repeat(17)), &loaded).is_err());
    }

    #[test]
    fn drying_payloads_match_the_reference_wire_shape() {
        let start: Value =
            serde_json::from_str(&drying_payload(128, Some((60, 8, "PETG")))).unwrap();
        let print = &start["print"];
        assert_eq!(print["command"], "ams_filament_drying");
        assert_eq!(print["ams_id"], 128);
        assert_eq!(print["mode"], 1);
        assert_eq!(print["temp"], 60);
        assert_eq!(print["duration"], 8);
        assert_eq!(print["filament"], "PETG");
        assert_eq!(print["cooling_temp"], 20);
        assert_eq!(print["humidity"], 0);
        assert_eq!(print["rotate_tray"], false);
        assert_eq!(print["close_power_conflict"], false);
        assert!(print["sequence_id"].is_string());

        let stop: Value = serde_json::from_str(&drying_payload(0, None)).unwrap();
        assert_eq!(stop["print"]["mode"], 0);
        assert_eq!(stop["print"]["temp"], 0);
        assert_eq!(stop["print"]["duration"], 0);
        assert_eq!(stop["print"]["cooling_temp"], 0);
        assert_eq!(stop["print"]["filament"], "");
    }

    #[test]
    fn drying_predicate_reads_the_targeted_unit() {
        let report = |id: &str, info: &str, minutes: i64| {
            json!({"print": {"gcode_state": "IDLE", "ams": {"ams": [
                {"id": "1", "info": "20", "dry_time": 300},
                {"id": id, "info": info, "dry_time": minutes}
            ]}}})
        };
        assert!(drying_reached(&report("0", "10", 0), 0, true)); // Checking counts as started
        assert!(!drying_reached(&report("0", "0", 720), 0, true)); // a countdown alone does not
        assert!(!drying_reached(&report("0", "0", 0), 0, true));
        assert!(drying_reached(&report("0", "40", 0), 0, false)); // Stopping
        assert!(drying_reached(&report("0", "0", 0), 0, false));
        assert!(!drying_reached(&report("0", "20", 100), 0, false));
        // Unit 1 is drying, but unit 0 is the target.
        assert!(!drying_reached(&report("0", "0", 0), 0, true));
        assert!(!drying_reached(&json!({"print": {}}), 0, true));
    }

    #[test]
    fn a_parked_countdown_neither_proves_nor_blocks_a_start() {
        let report: Value = serde_json::from_slice(include_bytes!(
            "../../../../fixtures/bambu/mqtt/ams-ht-parked-drying-countdown/report.json"
        ))
        .unwrap();
        let units = ams_data(report["print"].as_object().unwrap())
            .unwrap()
            .units;
        let drying = units[0].drying.as_ref().unwrap();
        assert_eq!(drying.status, DryingStatus::Off);
        assert_eq!(drying.minutes_remaining, Some(720));
        assert!(!drying.active);
        assert_eq!(start_block_reason(drying), None);
        assert!(!drying_reached(&report, 128, true));
        // Stop still reaches the unit, so the leftover timer can be cleared.
        assert!(!stop_is_noop(drying));
    }

    fn drying_test_client(port: u16, host: String) -> Client {
        let profile = Profile::with_timeout(host, "SN001", true, Duration::from_secs(5)).unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) = open_tls(&connector, &profile, port, None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Client::new(profile);
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });
        client
    }

    /// Answers every pushall with `idle` until the drying command arrives,
    /// acks it, then answers the next pushall with `after`. Returns the command.
    fn drying_broker(fun2: &'static str, after: Value) -> (String, u16, thread::JoinHandle<Value>) {
        let idle = json!({"print": {"gcode_state": "IDLE", "mc_percent": 0, "fun2": fun2,
                "ams": {"ams": [{"id": "0", "info": "3", "dry_time": 0, "dry_sf_reason": [],
                    "tray": [{"id": "0", "tray_type": "PETG"}]}]}}});
        control_broker(idle, after)
    }

    fn control_broker(idle: Value, after: Value) -> (String, u16, thread::JoinHandle<Value>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            let connect = read_test_packet(&mut stream);
            assert_eq!(connect.kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();
            let mut command: Option<Value> = None;
            loop {
                let packet = read_test_packet(&mut stream);
                if packet.kind >> 4 != 3 {
                    continue;
                }
                let payload = mqtt_publish_payload(packet.kind, &packet.payload).unwrap();
                if is_pushall_payload(&payload) {
                    let done = command.is_some();
                    write_test_report(&mut stream, if done { &after } else { &idle });
                    if done {
                        return command.unwrap();
                    }
                    continue;
                }
                let value: Value = serde_json::from_slice(&payload).unwrap();
                write_test_report(
                    &mut stream,
                    &json!({"print": {
                        "sequence_id": value["print"]["sequence_id"],
                        "command": value["print"]["command"], "result": "success"}}),
                );
                command = Some(value);
            }
        });
        (address.ip().to_string(), address.port(), server)
    }

    #[test]
    fn skip_object_checks_the_effective_list_and_exact_id() {
        let before = json!({"print":{"gcode_state":"RUNNING","s_obj":[2]}});
        let after = json!({"print":{"gcode_state":"RUNNING","s_obj":[2,"7"]}});
        assert!(!object_skipped(&before, 7));
        assert!(!object_skipped(
            &json!({"print":{"command":"skip_objects","obj_list":[7],"result":"success"}}),
            7
        ));
        let (host, port, server) = control_broker(before, after);
        let client = drying_test_client(port, host);
        client
            .job_skip_object(Some("access-code"), None, 7)
            .unwrap();
        let command = server.join().unwrap();
        assert_eq!(command["print"]["command"], "skip_objects");
        assert_eq!(command["print"]["obj_list"], json!([7]));
    }

    #[test]
    fn starting_a_drying_cycle_publishes_the_command_and_waits_for_the_phase() {
        let drying = json!({"print": {"gcode_state": "IDLE", "mc_percent": 0, "fun2": "20",
            "ams": {"ams": [{"id": "0", "info": "23", "dry_time": 480, "tray": []}]}}});
        let (host, port, server) = drying_broker("20", drying);
        let client = drying_test_client(port, host);

        let result = client
            .ams_drying_set(
                Some("access-code"),
                None,
                0,
                &DryingRequest::Start {
                    temperature_c: 60,
                    hours: 8,
                    filament: None,
                },
            )
            .unwrap();

        assert_eq!(
            result,
            DryingResult {
                ams_id: 0,
                active: true
            }
        );
        let command = server.join().unwrap();
        assert_eq!(command["print"]["filament"], "PETG"); // loaded tray fallback
        assert_eq!(command["print"]["temp"], 60);
        assert_eq!(command["print"]["duration"], 8);
    }

    #[test]
    fn screen_only_printers_are_never_sent_a_drying_command() {
        // No fun2 bit 5: P1-class firmware acks and ignores the command.
        let (host, port, _server) = drying_broker("0", json!({}));
        let client = drying_test_client(port, host);
        let result = client.ams_drying_set(
            Some("access-code"),
            None,
            0,
            &DryingRequest::Start {
                temperature_c: 45,
                hours: 4,
                filament: None,
            },
        );
        assert!(matches!(result, Err(Error::Unsupported(_))));
        // The broker thread is blocked on read until `client` drops at the
        // end of this test, which closes the socket and ends the thread on
        // EOF; it is not left running until process exit.
    }

    #[test]
    fn start_block_reason_table() {
        let drying = |active, blocked_reasons: &[&'static str]| AmsDrying {
            status: DryingStatus::Off,
            active,
            minutes_remaining: None,
            setting: None,
            blocked_reasons: blocked_reasons.to_vec(),
            controllable: true,
        };
        // (active, blocked_reasons, expected)
        let cases = [
            (drying(true, &[]), Some("the AMS is already drying")),
            (drying(false, &["already_drying"]), None),
            (
                drying(false, &["already_drying", "insufficient_power"]),
                Some(
                    "insufficient power: too many AMS units drying or an external PSU is required",
                ),
            ),
            (drying(false, &[]), None),
        ];
        for (drying, expected) in cases {
            assert_eq!(start_block_reason(&drying), expected, "{drying:?}");
        }
    }

    #[test]
    fn stop_is_noop_table() {
        let drying = |status, minutes_remaining| AmsDrying {
            status,
            active: unit_drying_active(minutes_remaining, status),
            minutes_remaining,
            setting: None,
            blocked_reasons: Vec::new(),
            controllable: true,
        };
        // (status, minutes_remaining, expected no-op)
        let cases = [
            (drying(DryingStatus::Off, None), true),
            (drying(DryingStatus::HeatOutOfControl, None), false),
            (drying(DryingStatus::Error, None), false),
            (drying(DryingStatus::Unknown, None), false),
            (drying(DryingStatus::Drying, Some(10)), false),
        ];
        for (drying, expected) in cases {
            assert_eq!(stop_is_noop(&drying), expected, "{drying:?}");
        }
    }

    #[test]
    fn drying_respects_the_signing_gate() {
        let profile =
            Profile::with_timeout("203.0.113.1", "SN001", true, Duration::from_millis(50)).unwrap();
        let client = Client::new(profile);
        let mut capabilities = RuntimeCapabilities::for_model("H2D");
        capabilities.authorization = AuthorizationMode::SigningRequired;
        *client.capabilities.lock().unwrap() = Some(capabilities);

        assert!(matches!(
            client.ams_drying_set(Some("code"), None, 0, &DryingRequest::Stop),
            Err(Error::AuthorizationRequired(MutationClass::Drying))
        ));
    }

    #[test]
    fn a_cold_client_resolves_authorization_before_it_mutates() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            let connect = read_test_packet(&mut stream);
            assert_eq!(connect.kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            let poll = read_test_packet(&mut stream);
            assert!(is_pushall_payload(
                &mqtt_publish_payload(poll.kind, &poll.payload).unwrap()
            ));
            let report = json!({"print": {
                "gcode_state": "IDLE",
                "mc_percent": 0,
                "security": {"signing_required": true}
            }});
            let mut payload = Vec::new();
            mqtt_string(&mut payload, "device/SN001/report").unwrap();
            payload.extend_from_slice(report.to_string().as_bytes());
            let mut packet = vec![0x30];
            mqtt_remaining_length(&mut packet, payload.len()).unwrap();
            packet.extend_from_slice(&payload);
            stream.write_all(&packet).unwrap();
            stream.flush().unwrap();
        });

        let profile = Profile::with_timeout(host, "SN001", true, Duration::from_secs(5)).unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) = open_tls(&connector, &profile, port, None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Client::new(profile);
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });

        // The client has never resolved capabilities, so the gate must fetch
        // status itself rather than falling through as Unknown.
        assert!(matches!(
            client.fan_set(Some("access-code"), None, "partCooling", 50),
            Err(Error::AuthorizationRequired(MutationClass::Fan))
        ));
        server.join().unwrap();
    }

    #[test]
    fn emergency_stop_uses_cached_authorization_without_fetching_status() {
        let profile =
            Profile::with_timeout("203.0.113.1", "SN001", true, Duration::from_millis(50)).unwrap();
        let client = Client::new(profile);
        let mut capabilities = RuntimeCapabilities::for_model("X1C");
        capabilities.authorization = AuthorizationMode::SigningRequired;
        *client.capabilities.lock().unwrap() = Some(capabilities);

        // Unroutable host: reaching the network at all would time out instead.
        assert!(matches!(
            client.authorize_mutation(Some("code"), None, MutationClass::EmergencyStop),
            Err(Error::AuthorizationRequired(MutationClass::EmergencyStop))
        ));

        // A cold emergency stop stays permitted rather than blocking on status.
        let cold = Client::new(
            Profile::with_timeout("203.0.113.1", "SN001", true, Duration::from_millis(50)).unwrap(),
        );
        assert!(
            cold.authorize_mutation(Some("code"), None, MutationClass::EmergencyStop)
                .is_ok()
        );
    }

    #[test]
    fn an_unreachable_printer_blocks_mqtt_mutations_but_not_file_writes() {
        // Unroutable host: the gate's status resolve cannot succeed.
        let cold = || {
            Client::new(
                Profile::with_timeout("203.0.113.1", "SN001", true, Duration::from_millis(50))
                    .unwrap(),
            )
        };

        // Classes that end in an MQTT command surface the transport error.
        assert!(
            cold()
                .authorize_mutation(Some("code"), None, MutationClass::Fan)
                .is_err()
        );

        // File writes travel over FTPS/:6000 and needed no MQTT before the
        // gate existed, so an unreachable broker must not block them.
        assert!(
            cold()
                .authorize_mutation(Some("code"), None, MutationClass::FileWrite)
                .is_ok()
        );
    }

    #[test]
    fn emergency_stop_does_not_wait_for_the_reusable_session_lock() {
        let profile =
            Profile::with_timeout("127.0.0.1", "SN001", true, Duration::from_millis(20)).unwrap();
        let client = Arc::new(Client::new(profile));
        let holder = client.clone();
        let (locked_tx, locked_rx) = mpsc::channel();
        let thread = thread::spawn(move || {
            let _guard = holder.mqtt.lock().unwrap();
            locked_tx.send(()).unwrap();
            thread::sleep(Duration::from_millis(100));
        });
        locked_rx.recv().unwrap();

        let started = Instant::now();
        let result = client.emergency_stop(Some("access-code"), None);

        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_millis(80));
        thread.join().unwrap();
    }

    #[test]
    fn emergency_stop_succeeds_while_the_reusable_session_is_locked() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            let command = read_test_packet(&mut stream);
            let command_payload = mqtt_publish_payload(command.kind, &command.payload).unwrap();
            assert!(String::from_utf8_lossy(&command_payload).contains("M112"));
            let sequence = payload_sequence_id(&command_payload).unwrap();
            let refresh = read_test_packet(&mut stream);
            assert!(is_pushall_payload(
                &mqtt_publish_payload(refresh.kind, &refresh.payload).unwrap()
            ));
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "sequence_id": sequence,
                    "command": "gcode_line",
                    "result": "success"
                }}),
            );
            write_test_report(
                &mut stream,
                &json!({"print": {
                    "gcode_state": "IDLE",
                    "mc_percent": 0
                }}),
            );
        });

        let profile = Profile::with_timeout(host, "SN001", true, Duration::from_secs(2)).unwrap();
        let client = Arc::new(Client::new(profile));
        let holder = client.clone();
        let (locked_tx, locked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let lock_holder = thread::spawn(move || {
            let _guard = holder.mqtt.lock().unwrap();
            locked_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        locked_rx.recv().unwrap();

        let stopping_client = client.clone();
        let (result_tx, result_rx) = mpsc::channel();
        let stop = thread::spawn(move || {
            let result = stopping_client
                .exchange_fresh_on_port(
                    Some("access-code"),
                    None,
                    port,
                    gcode_payload("M112"),
                    is_full_report,
                )
                .map(|_| ());
            result_tx.send(result).unwrap();
        });
        let result = result_rx.recv_timeout(Duration::from_secs(2));
        release_tx.send(()).unwrap();
        lock_holder.join().unwrap();
        stop.join().unwrap();

        result.unwrap().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn cached_status_retry_shares_one_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            stream.flush().unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();
            assert_eq!(read_test_packet(&mut stream).kind, 0x30);
            thread::sleep(Duration::from_millis(100));
        });

        let profile = Profile::with_timeout(host, "SN001", true, Duration::from_secs(2)).unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) = open_tls(&connector, &profile, port, None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Client::new(profile);
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });

        let started = Instant::now();
        let result = client.poll_status(Some("access-code"), None, Duration::from_millis(20));

        assert!(matches!(result, Err(Error::Timeout)));
        assert!(started.elapsed() < Duration::from_millis(80));
        server.join().unwrap();
    }

    #[test]
    fn commands_reuse_a_cached_session_with_sequence_correlated_reports() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let acceptor = test_acceptor();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = acceptor.accept(socket).unwrap();
            let connect = read_test_packet(&mut stream);
            assert_eq!(connect.kind, 0x10);
            stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
            let subscribe = read_test_packet(&mut stream);
            let id = &subscribe.payload[..2];
            stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
            stream.flush().unwrap();

            // The cold client's first mutation resolves authorization before
            // it mutates, which costs one extra status exchange.
            let resolve = read_test_packet(&mut stream);
            assert!(is_pushall_payload(
                &mqtt_publish_payload(resolve.kind, &resolve.payload).unwrap()
            ));
            write_test_report(
                &mut stream,
                &json!({"print": {"gcode_state": "IDLE", "mc_percent": 0}}),
            );

            for _ in 0..2 {
                let command = read_test_packet(&mut stream);
                let command = mqtt_publish_payload(command.kind, &command.payload).unwrap();
                // A requested subset still goes out as the full sequence.
                let gcode: Value = serde_json::from_slice(&command).unwrap();
                assert_eq!(gcode["print"]["param"], "G28");
                let sequence = payload_sequence_id(&command).unwrap();
                let command_name = command_correlation(&command).unwrap().command;
                let refresh = read_test_packet(&mut stream);
                assert!(is_pushall_payload(
                    &mqtt_publish_payload(refresh.kind, &refresh.payload).unwrap()
                ));

                for report in [
                    json!({"print": {"sequence_id": sequence, "command": command_name, "result": "success"}}),
                    json!({"print": {"gcode_state": "IDLE", "mc_percent": 0}}),
                ] {
                    let mut payload = Vec::new();
                    mqtt_string(&mut payload, "device/SN001/report").unwrap();
                    payload.extend_from_slice(report.to_string().as_bytes());
                    let mut packet = vec![0x30];
                    mqtt_remaining_length(&mut packet, payload.len()).unwrap();
                    packet.extend_from_slice(&payload);
                    stream.write_all(&packet).unwrap();
                }
                stream.flush().unwrap();
            }
        });

        let profile = Profile::with_timeout(host, "SN001", true, Duration::from_secs(2)).unwrap();
        let connector = tls_connector().unwrap();
        let deadline = deadline_after(profile.timeout()).unwrap();
        let (stream, _) = open_tls(&connector, &profile, port, None, false, deadline).unwrap();
        let mut mqtt = MqttConnection::new(stream, profile.mqtt_topics(), deadline);
        mqtt.connect("access-code").unwrap();
        mqtt.subscribe().unwrap();
        let identity = profile.connection_identity(Some("access-code"), None);
        let client = Client::new(profile);
        *client.mqtt.lock().unwrap() = Some(CachedConnection { identity, mqtt });

        client
            .motion_home(Some("access-code"), None, &[crate::moonraker::Axis::X])
            .unwrap();
        client
            .motion_home(Some("access-code"), None, &[crate::moonraker::Axis::Z])
            .unwrap();

        server.join().unwrap();
        assert!(client.mqtt.lock().unwrap().is_some());
    }

    fn mqtt_server() -> (String, u16, mpsc::Receiver<String>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let acceptor = test_acceptor();
        let (sender, credentials) = mpsc::channel();
        let server = thread::spawn(move || {
            for status_request in [false, true] {
                let (socket, _) = listener.accept().unwrap();
                let mut stream = acceptor.accept(socket).unwrap();
                let connect = read_test_packet(&mut stream);
                assert_eq!(connect.kind, 0x10);
                sender.send(connect_password(&connect.payload)).unwrap();
                stream.write_all(&[0x20, 0x02, 0, 0]).unwrap();
                stream.flush().unwrap();

                if !status_request {
                    continue;
                }
                let subscribe = read_test_packet(&mut stream);
                assert_eq!(subscribe.kind, 0x82);
                let id = &subscribe.payload[..2];
                stream.write_all(&[0x90, 0x03, id[0], id[1], 0]).unwrap();
                stream.flush().unwrap();
                let publish = read_test_packet(&mut stream);
                assert_eq!(publish.kind, 0x30);
                let report = br#"{"print":{"gcode_state":"IDLE","mc_percent":0}}"#;
                let mut payload = Vec::new();
                mqtt_string(&mut payload, "device/SN001/report").unwrap();
                payload.extend_from_slice(report);
                let mut packet = vec![0x30];
                mqtt_remaining_length(&mut packet, payload.len()).unwrap();
                packet.extend_from_slice(&payload);
                stream.write_all(&packet).unwrap();
                stream.flush().unwrap();
            }
        });
        (host, address.port(), credentials, server)
    }

    fn connect_password(payload: &[u8]) -> String {
        let mut offset = 0;
        let protocol = mqtt_test_string(payload, &mut offset);
        assert_eq!(protocol, "MQTT");
        offset += 4; // protocol version, flags, and keepalive
        let _client_id = mqtt_test_string(payload, &mut offset);
        let username = mqtt_test_string(payload, &mut offset);
        assert_eq!(username, MQTT_USERNAME);
        mqtt_test_string(payload, &mut offset)
    }

    fn mqtt_test_string(payload: &[u8], offset: &mut usize) -> String {
        let length = usize::from(u16::from_be_bytes([payload[*offset], payload[*offset + 1]]));
        *offset += 2;
        let end = *offset + length;
        let value = std::str::from_utf8(&payload[*offset..end])
            .unwrap()
            .to_owned();
        *offset = end;
        value
    }

    fn read_test_packet(stream: &mut impl Read) -> MqttPacket {
        let mut pending = Vec::new();
        loop {
            if let Some(packet) = take_mqtt_packet(&mut pending).unwrap() {
                return packet;
            }
            let mut chunk = [0; 512];
            let read = stream.read(&mut chunk).unwrap();
            assert!(read > 0, "stream closed mid-packet");
            pending.extend_from_slice(&chunk[..read]);
        }
    }

    fn write_test_report(stream: &mut impl Write, report: &Value) {
        let mut payload = Vec::new();
        mqtt_string(&mut payload, "device/SN001/report").unwrap();
        payload.extend_from_slice(report.to_string().as_bytes());
        let mut packet = vec![0x30];
        mqtt_remaining_length(&mut packet, payload.len()).unwrap();
        packet.extend_from_slice(&payload);
        stream.write_all(&packet).unwrap();
        stream.flush().unwrap();
    }

    /// The printer's FTP server refuses a data connection whose TLS session was
    /// already used to resume (`522 session reuse required`), so the connection
    /// keeps the control session as DER and decodes a fresh object per
    /// transfer. Guard that a re-decoded session still resumes.
    #[test]
    fn ftp_commands_and_their_terminator_share_one_record() {
        // The A1 firmware reads a whole command per TLS record, so a reply is
        // only ever in step when the CRLF travels with the verb.
        let acceptor = std::sync::Arc::new(test_acceptor());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, records) = mpsc::channel();
        let server = thread::spawn(move || {
            let mut stream = acceptor.accept(listener.accept().unwrap().0).unwrap();
            let mut buffer = [0; 512];
            let read = stream.read(&mut buffer).unwrap();
            sender.send(buffer[..read].to_vec()).unwrap();
            stream.write_all(b"331 \r\n").unwrap();
            stream.flush().unwrap();
        });

        let connector = tls_connector().unwrap();
        let socket = TcpStream::connect(address).unwrap();
        let ssl = connector
            .configure()
            .unwrap()
            .verify_hostname(false)
            .into_ssl("SN001")
            .unwrap();
        let mut control = SslStream::new(ssl, socket).unwrap();
        control.connect().unwrap();
        let mut connection = FtpsConnection {
            control,
            connector,
            profile: Profile::new("127.0.0.1", "SN001", true).unwrap(),
            fingerprint: None,
            timeout: Duration::from_secs(5),
            session: None,
            pending: Vec::new(),
            last_reply: String::new(),
        };

        let reply = connection.command("USER bblp").unwrap();

        server.join().unwrap();
        assert_eq!(reply.code, 331);
        assert_eq!(records.recv().unwrap(), b"USER bblp\r\n");
    }

    #[test]
    fn a_cleartext_421_on_the_ftps_port_is_a_busy_file_service() {
        let refusal =
            include_str!("../../../../fixtures/bambu/ftps/cleartext-421-refusal/greeting.txt");
        // Any other cleartext answer is still a failed TLS handshake.
        for (greeting, busy) in [(refusal, true), ("220 Service ready.", false)] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = thread::spawn(move || {
                // The TLS handshake, then the plain read that follows it.
                for _ in 0..2 {
                    let (mut socket, _) = listener.accept().unwrap();
                    socket
                        .write_all(format!("{}\r\n", greeting.trim_end()).as_bytes())
                        .unwrap();
                    while let Ok(1..) = socket.read(&mut [0; 512]) {}
                }
            });
            let profile = Profile::new("127.0.0.1", "SN001", true).unwrap();

            let error = FtpsConnection::open_on_port(&profile, port, Some("access-code"), None)
                .err()
                .unwrap();

            server.join().unwrap();
            assert_eq!(matches!(error, Error::FileServiceBusy), busy, "{error}");
            assert_eq!(matches!(error, Error::Tls), !busy, "{error}");
        }
    }

    /// A logged-in control connection to a printer-side session that accepts
    /// one `STOR /cube.3mf`, reads its data channel to the end, and then lets
    /// `finish` answer on the control channel. Like the affected firmware, the
    /// server never sends a TLS close_notify of its own. It yields the bytes
    /// it stored and whether the client ended the data channel with one.
    fn ftp_upload_session(
        timeout: Duration,
        finish: impl FnOnce(&mut SslStream<TcpStream>) + Send + 'static,
    ) -> (FtpsConnection, thread::JoinHandle<(Vec<u8>, bool)>) {
        let acceptor = test_acceptor();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut control = acceptor.accept(listener.accept().unwrap().0).unwrap();
            let mut command = [0; 64];
            let read = control.read(&mut command).unwrap();
            assert_eq!(&command[..read], b"EPSV\r\n");
            let passive = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = passive.local_addr().unwrap().port();
            control
                .write_all(
                    format!("229 Entering Extended Passive Mode (|||{port}|)\r\n").as_bytes(),
                )
                .unwrap();
            let read = control.read(&mut command).unwrap();
            assert_eq!(&command[..read], b"STOR /cube.3mf\r\n");
            control.write_all(b"150 Ok to send data.\r\n").unwrap();
            let mut data = acceptor.accept(passive.accept().unwrap().0).unwrap();
            let mut stored = Vec::new();
            let mut chunk = [0; 512];
            // A closed data channel reads as zero bytes or as an error,
            // depending on how the TLS library reports a missing close_notify.
            while let Ok(read @ 1..) = data.read(&mut chunk) {
                stored.extend_from_slice(&chunk[..read]);
            }
            let closed_by_tls = data
                .get_shutdown()
                .contains(openssl::ssl::ShutdownState::RECEIVED);
            finish(&mut control);
            (stored, closed_by_tls)
        });

        let connector = tls_connector().unwrap();
        let ssl = connector
            .configure()
            .unwrap()
            .verify_hostname(false)
            .into_ssl("SN001")
            .unwrap();
        let mut control = SslStream::new(ssl, TcpStream::connect(address).unwrap()).unwrap();
        control.connect().unwrap();
        let connection = FtpsConnection {
            control,
            connector,
            profile: Profile::new("127.0.0.1", "SN001", true).unwrap(),
            fingerprint: None,
            timeout,
            session: None,
            pending: Vec::new(),
            last_reply: String::new(),
        };
        (connection, server)
    }

    #[test]
    fn an_upload_waits_out_a_late_completion_reply_but_not_a_missing_one() {
        // The printer is still writing the file out when the last byte
        // arrives, so its 226 trails the data channel by several command
        // timeouts. 4 MiB at the slowest accepted rate is a 64 s budget.
        let timeout = Duration::from_millis(100);
        let (mut connection, server) = ftp_upload_session(timeout, move |control| {
            thread::sleep(timeout * 4);
            control.write_all(b"226 Transfer complete.\r\n").unwrap();
        });
        let uploaded = connection.upload("/cube.3mf", &mut &b"G28\n"[..], 4 << 20);
        assert_eq!(uploaded.unwrap(), 4);
        assert_eq!(server.join().unwrap().0, b"G28\n");

        // A reply that never comes still fails the upload, and a file too
        // small to earn a longer budget is given the minimum one.
        let (mut connection, server) = ftp_upload_session(timeout, |control| {
            let _ = control.read(&mut [0; 16]);
        });
        let started = Instant::now();
        assert!(matches!(
            connection.upload("/cube.3mf", &mut &b"G28\n"[..], 4),
            Err(Error::Timeout)
        ));
        assert!(started.elapsed() >= timeout * (FTP_TRANSFER_TIMEOUT_FACTOR - 1));
        drop(connection);
        server.join().unwrap();
    }

    #[test]
    fn an_upload_sends_close_notify_without_waiting_for_the_printers() {
        let (mut connection, server) = ftp_upload_session(Duration::from_millis(100), |control| {
            control.write_all(b"226 Transfer complete.\r\n").unwrap();
        });
        // Waiting for the printer's close_notify would use up this 64 s budget.
        let started = Instant::now();
        let uploaded = connection.upload("/cube.3mf", &mut &b"G28\n"[..], 4 << 20);

        assert_eq!(uploaded.unwrap(), 4);
        assert!(started.elapsed() < Duration::from_secs(30));
        assert!(server.join().unwrap().1, "a complete upload sends one");

        // A transfer cut short must not look complete to the printer.
        struct Unreadable;
        impl Read for Unreadable {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::InvalidData.into())
            }
        }
        let (mut connection, server) = ftp_upload_session(Duration::from_millis(100), |control| {
            let refusal = b"426 Failure reading network stream.\r\n";
            control.write_all(refusal).unwrap();
        });
        assert!(connection.upload("/cube.3mf", &mut Unreadable, 4).is_err());
        assert!(!server.join().unwrap().1, "a failed upload sends none");
    }

    #[test]
    fn a_der_encoded_session_resumes_more_than_once() {
        let acceptor = std::sync::Arc::new(test_acceptor());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let acceptor = acceptor.clone();
                thread::spawn(move || {
                    let _ = acceptor.accept(stream.unwrap());
                });
            }
        });

        let connector = tls_connector().unwrap();
        let handshake = |session: Option<&SslSessionRef>| {
            let socket = TcpStream::connect(address).unwrap();
            let mut ssl = connector
                .configure()
                .unwrap()
                .verify_hostname(false)
                .into_ssl("SN001")
                .unwrap();
            if let Some(session) = session {
                unsafe { ssl.set_session(session) }.unwrap();
            }
            let mut stream = SslStream::new(ssl, socket).unwrap();
            stream.connect().unwrap();
            stream
        };

        let control = handshake(None);
        let der = control.ssl().session().unwrap().to_der().unwrap();

        for attempt in 1..=2 {
            let session = SslSession::from_der(&der).unwrap();
            let data = handshake(Some(&session));
            assert!(
                data.ssl().session_reused(),
                "transfer {attempt} did not resume the control session"
            );
        }
    }

    #[test]
    fn idle_timeouts_can_be_rearmed_past_the_connect_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();

        let deadline = Instant::now() + Duration::from_millis(50);
        set_socket_timeout(&socket, deadline).unwrap();
        assert!(socket.read_timeout().unwrap().unwrap() <= Duration::from_millis(50));

        set_socket_idle_timeout(&socket, Duration::from_secs(10)).unwrap();
        assert!(socket.read_timeout().unwrap().unwrap() > Duration::from_secs(9));
        assert!(socket.write_timeout().unwrap().unwrap() > Duration::from_secs(9));
    }

    #[test]
    fn sequence_ids_stay_in_the_firmware_safe_range_and_wrap_to_one() {
        assert_eq!(wrap_sequence(0), 1);
        assert_eq!(wrap_sequence(41), 42);
        // Bambu firmware treats the sequence id as a signed 32-bit value.
        assert_eq!(wrap_sequence(MAX_SAFE_SEQUENCE - 1), MAX_SAFE_SEQUENCE);
        assert_eq!(wrap_sequence(MAX_SAFE_SEQUENCE), 1);
        assert_eq!(wrap_sequence(u64::MAX), 1);
    }

    fn test_acceptor() -> SslAcceptor {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_text("CN", "SN001").unwrap();
        let name = name.build();
        let serial = BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap();
        let mut certificate = X509::builder().unwrap();
        certificate.set_version(2).unwrap();
        certificate.set_serial_number(&serial).unwrap();
        certificate.set_subject_name(&name).unwrap();
        certificate.set_issuer_name(&name).unwrap();
        certificate
            .set_not_before(&Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        certificate
            .set_not_after(&Asn1Time::days_from_now(1).unwrap())
            .unwrap();
        certificate.set_pubkey(&key).unwrap();
        certificate.sign(&key, MessageDigest::sha256()).unwrap();
        let certificate = certificate.build();

        let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls()).unwrap();
        acceptor.set_private_key(&key).unwrap();
        acceptor.set_certificate(&certificate).unwrap();
        acceptor.build()
    }
}
