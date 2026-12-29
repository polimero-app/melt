//! Moonraker's HTTP status API, independent of profile storage and UI code.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use reqwest::{
    Method, StatusCode,
    blocking::{Client as HttpClient, ClientBuilder},
    header::{ACCEPT, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use url::Url;

use crate::{
    firmware_updates::{
        FirmwareEvidenceRole, FirmwareEvidenceSource, FirmwareUpdateAvailability,
        FirmwareUpdateComponent, FirmwareUpdateComponentKind, FirmwareUpdateIssue,
        FirmwareUpdateReport, FirmwareUpdateSource, FirmwareVersionEvidence, MAX_VERSION_BYTES,
        bounded_provider_text, provider_data_truncated,
    },
    trace::{SharedTracer, TraceEvent, next_tracer_generation},
};

pub const DEFAULT_PORT: u16 = 7125;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_JSON_RESPONSE_BYTES: u64 = 8 << 20;
const MAX_ERROR_RESPONSE_BYTES: u64 = 64 << 10;
const MAX_ERROR_REASON_BYTES: usize = 200;
const MIN_TRANSFER_BYTES_PER_SECOND: u64 = 64 << 10;
/// Klipper answers homing and print pause, resume and cancel only once the
/// G-code or macro has finished, so those requests outlast a network round
/// trip.
// ponytail: fixed ceiling; a homing sequence or macro that runs longer still
// times out while the printer carries on.
const LONG_COMMAND_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Debug)]
pub struct Profile {
    base_url: Url,
    insecure: bool,
    timeout: Duration,
    tracer: Option<SharedTracer>,
    tracer_generation: u64,
}

impl Profile {
    pub fn new(host: &str, insecure: bool, timeout: Duration) -> Result<Self, Error> {
        if host.is_empty() || host.trim() != host {
            return Err(Error::InvalidProfile);
        }
        if timeout.is_zero() {
            return Err(Error::InvalidTimeout);
        }

        let host = if host.contains("://") {
            host.to_owned()
        } else {
            format!("http://{host}")
        };
        // The parser drops a port equal to the scheme default, so an explicit
        // `:80` is only visible in the text.
        let explicit_port = host
            .split_once("://")
            .and_then(|(_, rest)| rest.split(['/', '?', '#']).next()?.rsplit_once(':'))
            .is_some_and(|(_, port)| {
                !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
            });
        let mut base_url = Url::parse(&host).map_err(|_| Error::InvalidProfile)?;
        if !matches!(base_url.scheme(), "http" | "https")
            || base_url.host_str().is_none()
            || base_url.username() != ""
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(Error::InvalidProfile);
        }
        if base_url.scheme() == "http" && base_url.port().is_none() && !explicit_port {
            base_url
                .set_port(Some(DEFAULT_PORT))
                .map_err(|_| Error::InvalidProfile)?;
        }
        let path = base_url.path().trim_end_matches('/').to_owned();
        base_url.set_path(&path);

        Ok(Self {
            base_url,
            insecure,
            timeout,
            tracer: None,
            tracer_generation: 0,
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub fn with_tracer(mut self, tracer: SharedTracer) -> Self {
        self.tracer = Some(tracer);
        self.tracer_generation = next_tracer_generation();
        self
    }

    pub(crate) fn connection_identity(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.base_url,
            self.insecure,
            self.timeout.as_nanos(),
            self.tracer_generation
        )
    }
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid Moonraker profile")]
    InvalidProfile,
    #[error("Moonraker timeout must be greater than zero")]
    InvalidTimeout,
    #[error("cannot build Moonraker HTTP client")]
    Client(#[source] reqwest::Error),
    #[error("invalid Moonraker API key")]
    InvalidAccessCode,
    #[error("Moonraker authentication rejected")]
    Authentication,
    /// The second field is Moonraker's own reason for the refusal, when it
    /// gave one, already reduced to a single bounded line.
    #[error("Moonraker request failed with status {0}")]
    HttpStatus(StatusCode, Option<String>),
    #[error("Moonraker transport failed")]
    Transport(#[source] reqwest::Error),
    #[error("Moonraker response is too large")]
    ResponseTooLarge,
    #[error("invalid response from Moonraker")]
    InvalidResponse,
    #[error("Moonraker response missing result")]
    MissingResult,
    #[error("Moonraker API returned an error")]
    Api,
    #[error("Moonraker rejected the update metadata refresh while the updater was busy")]
    UpdateRefreshRejected,
    #[error("invalid device path")]
    InvalidDevicePath,
    #[error("Moonraker response is missing a requested printer object")]
    MissingObject,
    #[error("Moonraker returned an unexpected state")]
    UnexpectedState,
    #[error("Moonraker operation timed out")]
    Timeout,
    #[error("Moonraker does not support {0}")]
    Unsupported(&'static str),
    #[error("invalid temperature target")]
    InvalidTemperatureTarget,
    #[error("invalid relative motion request")]
    InvalidJog,
    #[error("unknown speed profile")]
    InvalidSpeedProfile,
    #[error("destination file already exists")]
    FileAlreadyExists,
    #[error("upload destination is a directory")]
    DirectoryDestination,
    #[error("Moonraker returned an unexpected upload status")]
    UnexpectedUploadStatus,
    #[error("local file operation failed")]
    LocalIo(#[source] std::io::Error),
}

#[derive(Debug)]
pub struct Client {
    profile: Profile,
    http: HttpClient,
    transfer_http: HttpClient,
}

impl Client {
    pub fn new(profile: Profile) -> Result<Self, Error> {
        let http = ClientBuilder::new()
            .timeout(profile.timeout)
            .danger_accept_invalid_certs(profile.insecure)
            .redirect(Policy::none())
            .build()
            .map_err(Error::Client)?;
        let transfer_http = ClientBuilder::new()
            .connect_timeout(profile.timeout)
            .timeout(None)
            .danger_accept_invalid_certs(profile.insecure)
            .redirect(Policy::none())
            .build()
            .map_err(Error::Client)?;
        Ok(Self {
            profile,
            http,
            transfer_http,
        })
    }

    pub fn status(&self, access_code: Option<&str>) -> Result<Status, Error> {
        self.status_with_timeout(access_code, self.profile.timeout)
    }

    /// Checks the Moonraker update manager without installing or restarting anything.
    pub fn firmware_update_status(
        &self,
        access_code: Option<&str>,
        refresh: bool,
    ) -> Result<FirmwareUpdateReport, Error> {
        let result = if refresh {
            self.json_body_request(
                Method::POST,
                "machine/update/refresh",
                &json!({ "name": "klipper" }),
                access_code,
            )
        } else {
            self.json_request(Method::GET, "machine/update/status", &[], access_code)
        };

        match result {
            Ok(value) => Ok(moonraker_update_report(&value)),
            Err(Error::HttpStatus(StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND, _)) => {
                Ok(FirmwareUpdateReport::unsupported(
                    FirmwareUpdateSource::MoonrakerUpdateManager,
                    "updateManagerUnavailable",
                    "Moonraker's update manager is not available on this printer.",
                ))
            }
            // Moonraker answers a refresh with 503 while a print or an update
            // is in progress or the update manager is still starting.
            Err(Error::HttpStatus(StatusCode::SERVICE_UNAVAILABLE, Some(_))) if refresh => {
                Err(Error::UpdateRefreshRejected)
            }
            Err(error) => Err(error),
        }
    }

    pub fn status_with_timeout(
        &self,
        access_code: Option<&str>,
        timeout: Duration,
    ) -> Result<Status, Error> {
        let query = [
            ("webhooks", String::new()),
            ("print_stats", String::new()),
            ("virtual_sdcard", String::new()),
            ("extruder", String::new()),
            ("heater_bed", String::new()),
            ("fan", String::new()),
        ];
        let response = self.response_with_timeout(
            &self.http,
            Method::GET,
            "printer/objects/query",
            &query,
            access_code,
            Some(timeout),
        )?;
        let body = self.read_response(response, "GET printer/objects/query")?;
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| Error::InvalidResponse)?;
        if envelope.error.as_ref().is_some_and(|error| {
            error.message.to_ascii_lowercase().contains("unauthorized")
                || error.message.to_ascii_lowercase().contains("forbidden")
        }) {
            return Err(Error::Authentication);
        }
        if envelope.error.is_some() {
            return Err(Error::Api);
        }
        let result = envelope.result.ok_or(Error::MissingResult)?;
        let payload: StatusPayload =
            serde_json::from_value(result).map_err(|_| Error::InvalidResponse)?;

        Ok(Status::from_objects(payload.status))
    }

    pub fn file_roots() -> Vec<FileRoot> {
        vec![FileRoot {
            name: "gcodes",
            description: "Moonraker gcode storage",
            writable: true,
            capacity_bytes: None,
            free_bytes: None,
            metadata: BTreeMap::new(),
        }]
    }

    pub fn file_list(
        &self,
        access_code: Option<&str>,
        device_path: &str,
        recursive: bool,
    ) -> Result<FileList, Error> {
        let mut list = self.file_list_with_hidden(access_code, device_path, recursive)?;
        // Moonraker keeps thumbnails (`.thumbs`) and other housekeeping in
        // dot-entries.
        list.entries.retain(|entry| !entry.name.starts_with('.'));
        Ok(list)
    }

    fn file_list_with_hidden(
        &self,
        access_code: Option<&str>,
        device_path: &str,
        recursive: bool,
    ) -> Result<FileList, Error> {
        let device_path = normalize_device_path(device_path)?;
        let mut entries: Vec<FileEntry> =
            if recursive {
                let files: Vec<Value> = self.json_request(
                    Method::GET,
                    "server/files/list",
                    &[("root", "gcodes".into())],
                    access_code,
                )?;
                files
                    .iter()
                    .filter_map(file_entry_from_list_item)
                    .filter(|entry| under_device_path(&entry.path, &device_path))
                    .collect()
            } else {
                let directory: DirectoryListing = self.json_request(
                    Method::GET,
                    "server/files/directory",
                    &[("path", moonraker_path(&device_path))],
                    access_code,
                )?;
                directory
                    .dirs
                    .iter()
                    .filter_map(|item| file_entry_from_directory_item(item, &device_path, true))
                    .chain(directory.files.iter().filter_map(|item| {
                        file_entry_from_directory_item(item, &device_path, false)
                    }))
                    .collect()
            };
        entries.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(FileList { entries })
    }

    pub fn download_to(
        &self,
        access_code: Option<&str>,
        device_path: &str,
        destination: &mut dyn Write,
    ) -> Result<u64, Error> {
        let device_path = normalize_device_path(device_path)?;
        let relative = device_path.trim_start_matches('/');
        if relative.is_empty() {
            return Err(Error::InvalidDevicePath);
        }
        let endpoint = format!("server/files/gcodes/{relative}");
        // A request timeout is a deadline for the whole body. The client
        // timeout instead bounds the wait for the response and for each read,
        // so a stalled transfer fails while a large file takes as long as it
        // needs.
        let mut response = self.response(&self.http, Method::GET, &endpoint, &[], access_code)?;
        let label = format!("GET {endpoint}");
        let status = response.status();
        match std::io::copy(&mut response, destination) {
            Ok(bytes) => {
                self.trace(
                    TraceEvent::response("http", label)
                        .with_outcome(status.as_str())
                        .with_bytes(bytes),
                );
                Ok(bytes)
            }
            Err(error) => {
                self.trace_body_error(&label, &error);
                Err(map_body_error(error, Error::LocalIo))
            }
        }
    }

    pub fn upload_file(
        &self,
        access_code: Option<&str>,
        source: &Path,
        device_path: &str,
        overwrite: bool,
    ) -> Result<u64, Error> {
        let metadata = fs::metadata(source).map_err(Error::LocalIo)?;
        if !metadata.is_file() {
            return Err(Error::LocalIo(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "upload source is not a regular file",
            )));
        }
        let device_path = normalize_device_path(device_path)?;
        let (parent, filename) = device_path
            .rsplit_once('/')
            .filter(|(_, filename)| !filename.is_empty())
            .ok_or(Error::InvalidDevicePath)?;
        let parent = if parent.is_empty() { "/" } else { parent };
        match self.remote_file_type(access_code, parent, filename)? {
            Some(FileEntryType::Directory) => return Err(Error::DirectoryDestination),
            Some(FileEntryType::File) if !overwrite => return Err(Error::FileAlreadyExists),
            _ => {}
        }

        let form = reqwest::blocking::multipart::Form::new()
            .text("root", "gcodes")
            .text("path", parent.trim_start_matches('/').to_owned())
            .part(
                "file",
                reqwest::blocking::multipart::Part::reader(
                    File::open(source).map_err(Error::LocalIo)?,
                )
                .file_name(filename.to_owned()),
            );
        let url = self.endpoint("server/files/upload");
        let mut request = self
            .transfer_http
            .post(url)
            .header(ACCEPT, "application/json")
            .multipart(form)
            .timeout(transfer_timeout(self.profile.timeout, metadata.len()));
        if let Some(access_code) = access_code.filter(|value| !value.is_empty()) {
            let value = HeaderValue::from_str(access_code).map_err(|_| Error::InvalidAccessCode)?;
            request = request.header("X-Api-Key", value);
        }
        let label = "POST server/files/upload";
        self.trace(TraceEvent::request("http", label).with_bytes(metadata.len()));
        let response = match request.send() {
            Ok(response) => response,
            Err(error) => {
                let outcome = if error.is_timeout() {
                    "timeout"
                } else {
                    "transport_error"
                };
                self.trace(TraceEvent::response("http", label).with_outcome(outcome));
                return Err(map_request_error(error));
            }
        };
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                self.trace(
                    TraceEvent::response("http", label).with_outcome(response.status().as_str()),
                );
                return Err(Error::Authentication);
            }
            status if !status.is_success() => {
                self.trace(TraceEvent::response("http", label).with_outcome(status.as_str()));
                return Err(Error::HttpStatus(status, error_reason(response)));
            }
            StatusCode::CREATED => {}
            _ => {
                self.trace(
                    TraceEvent::response("http", label).with_outcome(response.status().as_str()),
                );
                return Err(Error::UnexpectedUploadStatus);
            }
        }
        let body = self.read_response(response, label)?;
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| Error::InvalidResponse)?;
        if envelope.error.as_ref().is_some_and(|error| {
            error.message.to_ascii_lowercase().contains("unauthorized")
                || error.message.to_ascii_lowercase().contains("forbidden")
        }) {
            return Err(Error::Authentication);
        }
        if envelope.error.is_some() {
            return Err(Error::Api);
        }
        envelope
            .item
            .or(envelope.result)
            .ok_or(Error::MissingResult)?;
        Ok(metadata.len())
    }

    pub fn delete_file(&self, access_code: Option<&str>, device_path: &str) -> Result<(), Error> {
        let device_path = normalize_device_path(device_path)?;
        let relative = device_path.trim_start_matches('/');
        if relative.is_empty() {
            return Err(Error::InvalidDevicePath);
        }
        let endpoint = format!("server/files/gcodes/{relative}");
        let response = self.response(&self.http, Method::DELETE, &endpoint, &[], access_code)?;
        let _ = self.read_response(response, &format!("DELETE {endpoint}"))?;
        Ok(())
    }

    pub fn job_start(
        &self,
        access_code: Option<&str>,
        device_path: &str,
    ) -> Result<JobResult, Error> {
        let device_path = normalize_device_path(device_path)?;
        let filename = device_path.trim_start_matches('/');
        if filename.is_empty() {
            return Err(Error::InvalidDevicePath);
        }
        self.post(
            "printer/print/start",
            &[("filename", filename.to_owned())],
            access_code,
        )?;
        self.wait_for_state(access_code, PrinterState::Printing)
    }

    pub fn job_skip_object(
        &self,
        access_code: Option<&str>,
        name: &str,
    ) -> Result<JobResult, Error> {
        // The identifier becomes one G-code argument. Never pass through a
        // script, whitespace, parameter delimiter or comment marker.
        if name.is_empty()
            || name.len() > 255
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        {
            return Err(Error::Unsupported("invalid object name"));
        }
        let query = ["print_stats", "webhooks", "exclude_object"];
        let initial = self.object_status(access_code, &query)?;
        let active = |status: &BTreeMap<String, Value>| {
            let state = map_state(status);
            if !matches!(state, PrinterState::Printing | PrinterState::Paused) {
                return Err(Error::UnexpectedState);
            }
            Ok(state)
        };
        active(&initial)?;
        let listed = initial
            .get("exclude_object")
            .and_then(|data| data.get("objects"))
            .and_then(Value::as_array)
            .is_some_and(|objects| {
                objects
                    .iter()
                    .any(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
            });
        if !listed {
            return Err(Error::Unsupported(
                "object missing from Klipper exclude_object",
            ));
        }
        let excluded = |status: &BTreeMap<String, Value>| {
            status
                .get("exclude_object")
                .and_then(|data| data.get("excluded_objects"))
                .and_then(Value::as_array)
                .is_some_and(|objects| objects.iter().any(|entry| entry.as_str() == Some(name)))
        };
        if excluded(&initial) {
            return Ok(JobResult {
                state: map_state(&initial),
            });
        }
        self.gcode(access_code, &format!("EXCLUDE_OBJECT NAME={name}"))?;
        let deadline = Instant::now() + self.profile.timeout;
        loop {
            let status = self.object_status_with_timeout(
                access_code,
                &query,
                remaining_operation(deadline)?,
            )?;
            let state = active(&status)?;
            if excluded(&status) {
                return Ok(JobResult { state });
            }
            sleep_for_poll(deadline)?;
        }
    }

    pub fn job_pause(&self, access_code: Option<&str>) -> Result<JobResult, Error> {
        self.post_long("printer/print/pause", &[], access_code)?;
        self.wait_for_state(access_code, PrinterState::Paused)
    }

    pub fn job_resume(&self, access_code: Option<&str>) -> Result<JobResult, Error> {
        self.post_long("printer/print/resume", &[], access_code)?;
        self.wait_for_state(access_code, PrinterState::Printing)
    }

    pub fn job_cancel(&self, access_code: Option<&str>) -> Result<JobResult, Error> {
        self.post_long("printer/print/cancel", &[], access_code)?;
        self.wait_for_state(access_code, PrinterState::Idle)
    }

    pub fn emergency_stop(&self, access_code: Option<&str>) -> Result<(), Error> {
        self.post("printer/emergency_stop", &[], access_code)
    }

    pub fn temperature_set(
        &self,
        access_code: Option<&str>,
        targets: TemperatureTargets,
    ) -> Result<TemperatureResult, Error> {
        if targets.chamber_celsius.is_some() {
            return Err(Error::Unsupported(
                "stock Klipper has no portable chamber heater command",
            ));
        }
        validate_temperature_targets(&targets)?;
        if targets.nozzle_celsius.is_none() && targets.bed_celsius.is_none() {
            return Err(Error::InvalidTemperatureTarget);
        }

        let mut objects = Vec::new();
        if targets.nozzle_celsius.is_some() {
            objects.push("extruder");
        }
        if targets.bed_celsius.is_some() {
            objects.push("heater_bed");
        }
        let available = self.object_status(access_code, &objects)?;
        if targets.nozzle_celsius.is_some() && !available.contains_key("extruder") {
            return Err(Error::MissingObject);
        }
        if targets.bed_celsius.is_some() && !available.contains_key("heater_bed") {
            return Err(Error::MissingObject);
        }

        let mut lines = Vec::new();
        if let Some(nozzle) = targets.nozzle_celsius {
            lines.push(format!("M104 S{nozzle}"));
        }
        if let Some(bed) = targets.bed_celsius {
            lines.push(format!("M140 S{bed}"));
        }
        self.gcode(access_code, &lines.join("\n"))?;

        let mut acknowledged = TemperatureTargets::default();
        if targets.nozzle_celsius.is_some() {
            acknowledged.nozzle_celsius =
                Some(self.wait_for_temperature_target(access_code, "extruder")?);
        }
        if targets.bed_celsius.is_some() {
            acknowledged.bed_celsius =
                Some(self.wait_for_temperature_target(access_code, "heater_bed")?);
        }
        Ok(TemperatureResult {
            targets: acknowledged,
        })
    }

    pub fn motion_home(
        &self,
        access_code: Option<&str>,
        axes: &[Axis],
    ) -> Result<MotionResult, Error> {
        let mut gcode = String::from("G28");
        for axis in axes {
            gcode.push(' ');
            gcode.push(axis.letter());
        }
        self.post_long("printer/gcode/script", &[("script", gcode)], access_code)?;
        Ok(MotionResult {
            state: MotionState::Accepted,
        })
    }

    pub fn motion_jog(
        &self,
        access_code: Option<&str>,
        delta: JogDelta,
    ) -> Result<MotionResult, Error> {
        validate_jog(&delta)?;
        let mut parts = Vec::new();
        if let Some(x) = delta.x_millimeters {
            parts.push(format!("X{x:.3}"));
        }
        if let Some(y) = delta.y_millimeters {
            parts.push(format!("Y{y:.3}"));
        }
        if let Some(z) = delta.z_millimeters {
            parts.push(format!("Z{z:.3}"));
        }
        if parts.is_empty() {
            return Err(Error::InvalidJog);
        }
        parts.push(format!("F{}", delta.feedrate_mm_per_min));
        // Saving and restoring the G-code state leaves the positioning mode
        // and feedrate as they were instead of forcing absolute mode.
        let moved = self.gcode(
            access_code,
            &format!(
                "SAVE_GCODE_STATE NAME=_melt_jog\nG91\nG1 {}\nRESTORE_GCODE_STATE NAME=_melt_jog",
                parts.join(" ")
            ),
        );
        // Klipper stops a script at the line it refuses, which would leave
        // relative positioning on.
        if matches!(moved, Err(Error::HttpStatus(..))) {
            let _ = self.gcode(access_code, "RESTORE_GCODE_STATE NAME=_melt_jog");
        }
        moved?;
        Ok(MotionResult {
            state: MotionState::Accepted,
        })
    }

    pub fn fan_set(
        &self,
        access_code: Option<&str>,
        fan: &str,
        speed_percent: u8,
    ) -> Result<FanResult, Error> {
        if fan != "partCooling" {
            return Err(Error::Unsupported(
                "stock Klipper only exposes the portable partCooling fan",
            ));
        }
        let pwm = (u16::from(speed_percent) * 255 + 50) / 100;
        let expected = self.fan_readback(access_code, f64::from(pwm) / 255.0)?;
        self.gcode(access_code, &format!("M106 S{pwm}"))?;
        self.wait_for_fan_speed(access_code, expected)?;
        Ok(FanResult {
            fan: fan.to_owned(),
            speed_percent,
        })
    }

    pub fn speed_set(
        &self,
        access_code: Option<&str>,
        speed_profile: &str,
    ) -> Result<SpeedResult, Error> {
        let percent = speed_percent(speed_profile).ok_or(Error::InvalidSpeedProfile)?;
        self.gcode(access_code, &format!("M220 S{percent}"))?;
        self.wait_for_speed_factor(access_code, percent)?;
        Ok(SpeedResult {
            speed_profile: speed_profile.to_owned(),
        })
    }

    fn post(
        &self,
        endpoint: &str,
        query: &[(&str, String)],
        access_code: Option<&str>,
    ) -> Result<(), Error> {
        self.json_request::<Value>(Method::POST, endpoint, query, access_code)
            .map(|_| ())
    }

    fn post_long(
        &self,
        endpoint: &str,
        query: &[(&str, String)],
        access_code: Option<&str>,
    ) -> Result<(), Error> {
        let timeout = self.profile.timeout.max(LONG_COMMAND_TIMEOUT);
        self.json_request_with_timeout::<Value>(
            Method::POST,
            endpoint,
            query,
            access_code,
            Some(timeout),
        )
        .map(|_| ())
    }

    fn remote_file_type(
        &self,
        access_code: Option<&str>,
        parent: &str,
        filename: &str,
    ) -> Result<Option<FileEntryType>, Error> {
        match self.file_list_with_hidden(access_code, parent, false) {
            Ok(listing) => Ok(listing
                .entries
                .into_iter()
                .find(|entry| entry.name == filename)
                .map(|entry| entry.entry_type)),
            Err(Error::HttpStatus(StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND, _)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn gcode(&self, access_code: Option<&str>, script: &str) -> Result<(), Error> {
        self.post(
            "printer/gcode/script",
            &[("script", script.to_owned())],
            access_code,
        )
    }

    fn wait_for_state(
        &self,
        access_code: Option<&str>,
        expected: PrinterState,
    ) -> Result<JobResult, Error> {
        let deadline = Instant::now() + self.profile.timeout;
        loop {
            let status = self.status_with_timeout(access_code, remaining_operation(deadline)?)?;
            if status.state == expected {
                return Ok(JobResult { state: expected });
            }
            if status.state == PrinterState::Error {
                return Err(Error::UnexpectedState);
            }
            sleep_for_poll(deadline)?;
        }
    }

    fn wait_for_temperature_target(
        &self,
        access_code: Option<&str>,
        object: &str,
    ) -> Result<f64, Error> {
        let deadline = Instant::now() + self.profile.timeout;
        loop {
            let objects = self.object_status_with_timeout(
                access_code,
                &[object],
                remaining_operation(deadline)?,
            )?;
            if let Some(target) = objects
                .get(object)
                .and_then(Value::as_object)
                .and_then(|status| number(status, "target"))
            {
                return Ok(target);
            }
            sleep_for_poll(deadline)?;
        }
    }

    /// Klipper reports `fan.speed` after applying `max_power` and `off_below`
    /// from the `[fan]` section, so the value a request settles at depends on
    /// the printer's configuration.
    fn fan_readback(&self, access_code: Option<&str>, requested: f64) -> Result<f64, Error> {
        let payload: StatusPayload = self.json_request(
            Method::GET,
            "printer/objects/query",
            &[("configfile", "settings".into())],
            access_code,
        )?;
        let fan = payload
            .status
            .get("configfile")
            .and_then(|configfile| configfile.get("settings")?.get("fan")?.as_object());
        let setting = |name, default| fan.and_then(|fan| number(fan, name)).unwrap_or(default);
        Ok(if requested < setting("off_below", 0.0) {
            0.0
        } else {
            requested * setting("max_power", 1.0)
        })
    }

    fn wait_for_fan_speed(&self, access_code: Option<&str>, expected: f64) -> Result<(), Error> {
        let deadline = Instant::now() + self.profile.timeout;
        loop {
            let objects = self.object_status_with_timeout(
                access_code,
                &["fan"],
                remaining_operation(deadline)?,
            )?;
            if objects
                .get("fan")
                .and_then(Value::as_object)
                .and_then(|status| number(status, "speed"))
                .is_some_and(|speed| (speed - expected).abs() <= 0.01)
            {
                return Ok(());
            }
            sleep_for_poll(deadline)?;
        }
    }

    fn wait_for_speed_factor(&self, access_code: Option<&str>, expected: u16) -> Result<(), Error> {
        let deadline = Instant::now() + self.profile.timeout;
        loop {
            let objects = self.object_status_with_timeout(
                access_code,
                &["gcode_move"],
                remaining_operation(deadline)?,
            )?;
            if objects
                .get("gcode_move")
                .and_then(Value::as_object)
                .and_then(|status| number(status, "speed_factor"))
                .is_some_and(|factor| (factor * 100.0 - f64::from(expected)).abs() < 0.5)
            {
                return Ok(());
            }
            sleep_for_poll(deadline)?;
        }
    }

    fn object_status(
        &self,
        access_code: Option<&str>,
        objects: &[&str],
    ) -> Result<BTreeMap<String, Value>, Error> {
        self.object_status_with_optional_timeout(access_code, objects, None)
    }

    fn object_status_with_timeout(
        &self,
        access_code: Option<&str>,
        objects: &[&str],
        timeout: Duration,
    ) -> Result<BTreeMap<String, Value>, Error> {
        self.object_status_with_optional_timeout(access_code, objects, Some(timeout))
    }

    fn object_status_with_optional_timeout(
        &self,
        access_code: Option<&str>,
        objects: &[&str],
        timeout: Option<Duration>,
    ) -> Result<BTreeMap<String, Value>, Error> {
        let query = objects
            .iter()
            .map(|object| (*object, String::new()))
            .collect::<Vec<_>>();
        let payload: StatusPayload = self.json_request_with_timeout(
            Method::GET,
            "printer/objects/query",
            &query,
            access_code,
            timeout,
        )?;
        Ok(payload.status)
    }

    fn json_request<T: DeserializeOwned>(
        &self,
        method: Method,
        endpoint: &str,
        query: &[(&str, String)],
        access_code: Option<&str>,
    ) -> Result<T, Error> {
        self.json_request_with_timeout(method, endpoint, query, access_code, None)
    }

    fn json_request_with_timeout<T: DeserializeOwned>(
        &self,
        method: Method,
        endpoint: &str,
        query: &[(&str, String)],
        access_code: Option<&str>,
        timeout: Option<Duration>,
    ) -> Result<T, Error> {
        let label = format!("{method} {endpoint}");
        let response =
            self.response_with_timeout(&self.http, method, endpoint, query, access_code, timeout)?;
        let body = self.read_response(response, &label)?;
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| Error::InvalidResponse)?;
        if envelope.error.as_ref().is_some_and(|error| {
            error.message.to_ascii_lowercase().contains("unauthorized")
                || error.message.to_ascii_lowercase().contains("forbidden")
        }) {
            return Err(Error::Authentication);
        }
        if envelope.error.is_some() {
            return Err(Error::Api);
        }
        serde_json::from_value(envelope.result.ok_or(Error::MissingResult)?)
            .map_err(|_| Error::InvalidResponse)
    }

    fn json_body_request<T: DeserializeOwned>(
        &self,
        method: Method,
        endpoint: &str,
        body: &Value,
        access_code: Option<&str>,
    ) -> Result<T, Error> {
        let label = format!("{method} {endpoint}");
        let url = self.endpoint(endpoint);
        let mut request = self
            .http
            .request(method, url)
            .header(ACCEPT, "application/json")
            .json(body);
        if let Some(access_code) = access_code.filter(|value| !value.is_empty()) {
            let value = HeaderValue::from_str(access_code).map_err(|_| Error::InvalidAccessCode)?;
            request = request.header("X-Api-Key", value);
        }
        self.trace(TraceEvent::request("http", label.as_str()));
        let response = match request.send() {
            Ok(response) => response,
            Err(error) => {
                let outcome = if error.is_timeout() {
                    "timeout"
                } else {
                    "transport_error"
                };
                self.trace(TraceEvent::response("http", label.as_str()).with_outcome(outcome));
                return Err(map_request_error(error));
            }
        };
        let status = response.status();
        match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                self.trace(TraceEvent::response("http", label).with_outcome(status.as_str()));
                return Err(Error::Authentication);
            }
            status if !status.is_success() => {
                self.trace(TraceEvent::response("http", label).with_outcome(status.as_str()));
                return Err(Error::HttpStatus(status, error_reason(response)));
            }
            _ => {}
        }
        let bytes = self.read_response(response, &label)?;
        let envelope: Envelope =
            serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)?;
        if envelope.error.as_ref().is_some_and(|error| {
            error.message.to_ascii_lowercase().contains("unauthorized")
                || error.message.to_ascii_lowercase().contains("forbidden")
        }) {
            return Err(Error::Authentication);
        }
        if envelope.error.is_some() {
            return Err(Error::Api);
        }
        serde_json::from_value(envelope.result.ok_or(Error::MissingResult)?)
            .map_err(|_| Error::InvalidResponse)
    }

    fn response(
        &self,
        http: &HttpClient,
        method: Method,
        endpoint: &str,
        query: &[(&str, String)],
        access_code: Option<&str>,
    ) -> Result<reqwest::blocking::Response, Error> {
        self.response_with_timeout(http, method, endpoint, query, access_code, None)
    }

    fn response_with_timeout(
        &self,
        http: &HttpClient,
        method: Method,
        endpoint: &str,
        query: &[(&str, String)],
        access_code: Option<&str>,
        timeout: Option<Duration>,
    ) -> Result<reqwest::blocking::Response, Error> {
        let mut url = self.endpoint(endpoint);
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        let label = format!("{method} {endpoint}");
        let mut request = http.request(method, url).header(ACCEPT, "application/json");
        if let Some(timeout) = timeout {
            request = request.timeout(timeout);
        }
        if let Some(access_code) = access_code.filter(|value| !value.is_empty()) {
            let value = HeaderValue::from_str(access_code).map_err(|_| Error::InvalidAccessCode)?;
            request = request.header("X-Api-Key", value);
        }
        self.trace(TraceEvent::request("http", label.as_str()));
        let response = match request.send() {
            Ok(response) => response,
            Err(error) => {
                let outcome = if error.is_timeout() {
                    "timeout"
                } else {
                    "transport_error"
                };
                self.trace(TraceEvent::response("http", label.as_str()).with_outcome(outcome));
                return Err(map_request_error(error));
            }
        };
        let status = response.status();
        match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                self.trace(TraceEvent::response("http", label).with_outcome(status.as_str()));
                Err(Error::Authentication)
            }
            status if !status.is_success() => {
                self.trace(TraceEvent::response("http", label).with_outcome(status.as_str()));
                Err(Error::HttpStatus(status, error_reason(response)))
            }
            _ => Ok(response),
        }
    }

    fn read_response(
        &self,
        response: reqwest::blocking::Response,
        label: &str,
    ) -> Result<Vec<u8>, Error> {
        if response
            .content_length()
            .is_some_and(|length| length > MAX_JSON_RESPONSE_BYTES)
        {
            self.trace(TraceEvent::response("http", label).with_outcome("response_too_large"));
            return Err(Error::ResponseTooLarge);
        }
        let status = response.status();
        let mut body = Vec::new();
        if let Err(error) = response
            .take(MAX_JSON_RESPONSE_BYTES + 1)
            .read_to_end(&mut body)
        {
            self.trace_body_error(label, &error);
            return Err(map_body_error(error, |_| Error::InvalidResponse));
        }
        if body.len() as u64 > MAX_JSON_RESPONSE_BYTES {
            self.trace(TraceEvent::response("http", label).with_outcome("response_too_large"));
            return Err(Error::ResponseTooLarge);
        }
        self.trace(
            TraceEvent::response("http", label)
                .with_outcome(status.as_str())
                .with_bytes(body.len() as u64),
        );
        Ok(body)
    }

    fn trace_body_error(&self, label: &str, error: &std::io::Error) {
        let outcome = if body_error_is_timeout(error) {
            "timeout"
        } else {
            "transport_error"
        };
        self.trace(TraceEvent::response("http", label).with_outcome(outcome));
    }

    fn trace(&self, event: TraceEvent) {
        if let Some(tracer) = &self.profile.tracer {
            tracer.record(event);
        }
    }

    fn endpoint(&self, endpoint: &str) -> Url {
        let mut url = self.profile.base_url.clone();
        // `Url::set_path` keeps `%` and resolves `%2e%2e`, so a file name
        // could be decoded into another name or climb out of its root.
        // Appending segment by segment percent-encodes each one, `%` included.
        if let Ok(mut segments) = url.path_segments_mut() {
            segments
                .pop_if_empty()
                .extend(endpoint.trim_start_matches('/').split('/'));
        }
        url
    }
}

fn moonraker_update_report(result: &Value) -> FirmwareUpdateReport {
    let Some(klipper) = result
        .get("version_info")
        .and_then(Value::as_object)
        .and_then(|versions| versions.get("klipper"))
        .and_then(Value::as_object)
    else {
        return FirmwareUpdateReport::unsupported(
            FirmwareUpdateSource::MoonrakerUpdateManager,
            "klipperUpdateUnavailable",
            "Moonraker does not expose a Klipper update-manager entry.",
        );
    };

    let mut issues = Vec::new();
    let current_version =
        bounded_update_value(klipper, &["version", "full_version_string"], &mut issues);
    let available_version = bounded_update_value(klipper, &["remote_version"], &mut issues);
    let current_hash = update_text(klipper, "current_hash");
    let remote_hash = update_text(klipper, "remote_hash");
    let hash_match = current_hash
        .zip(remote_hash)
        .map(|(current, remote)| current == remote);
    let version_match = current_version
        .as_deref()
        .zip(available_version.as_deref())
        .map(|(current, available)| current == available);
    // A checkout with local commits or on another branch differs from the
    // remote hash without being behind it, so the count decides when
    // Moonraker reports one; older servers fall back to the hash and version.
    let commits_behind = klipper
        .get("commits_behind_count")
        .and_then(Value::as_u64)
        .map(|count| count > 0)
        .or_else(|| {
            klipper
                .get("commits_behind")
                .and_then(Value::as_array)
                .map(|commits| !commits.is_empty())
        });
    let invalid = klipper.get("is_valid").and_then(Value::as_bool) == Some(false)
        || klipper.get("corrupt").and_then(Value::as_bool) == Some(true);
    let warnings = klipper
        .get("warnings")
        .is_some_and(|warnings| match warnings {
            Value::Null => false,
            Value::String(value) => !value.trim().is_empty(),
            Value::Array(values) => !values.is_empty(),
            Value::Object(values) => !values.is_empty(),
            Value::Bool(value) => *value,
            Value::Number(_) => true,
        });

    let availability = if invalid || warnings {
        issues.push(FirmwareUpdateIssue {
            code: "invalidRepositoryState",
            message: "Moonraker reports that the local Klipper updater cannot safely determine updates.",
        });
        FirmwareUpdateAvailability::Unknown
    } else if let Some(behind) = commits_behind {
        if behind {
            FirmwareUpdateAvailability::Available
        } else {
            FirmwareUpdateAvailability::Current
        }
    } else if hash_match.is_none() && version_match.is_none() {
        issues.push(FirmwareUpdateIssue {
            code: "incompleteUpdateData",
            message: "Moonraker did not provide enough version data to determine update availability.",
        });
        FirmwareUpdateAvailability::Unknown
    } else if hash_match == Some(false) || (hash_match.is_none() && version_match == Some(false)) {
        FirmwareUpdateAvailability::Available
    } else if hash_match == Some(true) || (hash_match.is_none() && version_match == Some(true)) {
        FirmwareUpdateAvailability::Current
    } else {
        issues.push(FirmwareUpdateIssue {
            code: "incompleteUpdateData",
            message: "Moonraker did not provide enough version data to determine update availability.",
        });
        FirmwareUpdateAvailability::Unknown
    };

    FirmwareUpdateReport::from_components(
        FirmwareUpdateSource::MoonrakerUpdateManager,
        vec![FirmwareUpdateComponent {
            id: "klipper".into(),
            label: "Klipper software".into(),
            kind: FirmwareUpdateComponentKind::PrinterSoftware,
            current_version: current_version.clone(),
            available_version: available_version.clone(),
            availability,
            required: false,
            serial: None,
            evidence: [
                current_version
                    .as_ref()
                    .map(|version| FirmwareVersionEvidence {
                        source: FirmwareEvidenceSource::MoonrakerUpdateManager,
                        role: FirmwareEvidenceRole::Installed,
                        version: Some(version.clone()),
                        required: false,
                    }),
                available_version
                    .as_ref()
                    .map(|version| FirmwareVersionEvidence {
                        source: FirmwareEvidenceSource::MoonrakerUpdateManager,
                        role: FirmwareEvidenceRole::UpstreamCurrent,
                        version: Some(version.clone()),
                        required: false,
                    }),
            ]
            .into_iter()
            .flatten()
            .collect(),
        }],
        issues,
    )
}

fn update_text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn bounded_update_value(
    object: &Map<String, Value>,
    keys: &[&str],
    issues: &mut Vec<FirmwareUpdateIssue>,
) -> Option<String> {
    let value = keys.iter().find_map(|key| update_text(object, key))?;
    let (value, truncated) = bounded_provider_text(value, MAX_VERSION_BYTES);
    if truncated
        && !issues
            .iter()
            .any(|issue| issue.code == "providerDataTruncated")
    {
        issues.push(provider_data_truncated());
    }
    Some(value)
}

/// Reads Moonraker's `{"error": {"message": …}}` from a refused request. The
/// body is read up to a fixed size, and a body that cannot be read or parsed
/// only loses the reason.
fn error_reason(response: reqwest::blocking::Response) -> Option<String> {
    let mut body = Vec::new();
    response
        .take(MAX_ERROR_RESPONSE_BYTES)
        .read_to_end(&mut body)
        .ok()?;
    let message = serde_json::from_slice::<Envelope>(&body)
        .ok()?
        .error?
        .message;
    bounded_reason(&message)
}

/// The text is supplied by the device and ends up in terminals and the
/// desktop, so only its first line is kept, without control characters and
/// up to a fixed length.
fn bounded_reason(message: &str) -> Option<String> {
    // Klipper's own errors arrive as the text of a Python dict,
    // `{'error': 'WebRequestError', 'message': '…'}`, with newlines escaped.
    let message = message
        .strip_prefix("{'error': ")
        .and_then(|rest| rest.split_once("'message': ")?.1.strip_suffix('}'))
        .and_then(|quoted| quoted.strip_prefix(['\'', '"'])?.strip_suffix(['\'', '"']))
        .unwrap_or(message);
    let line: String = message
        .split("\\n")
        .next()?
        .lines()
        .next()?
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let (line, _) = bounded_provider_text(&line, MAX_ERROR_REASON_BYTES);
    (!line.is_empty()).then_some(line)
}

fn map_request_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport(error)
    }
}

fn remaining_operation(deadline: Instant) -> Result<Duration, Error> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .ok_or(Error::Timeout)
}

pub(crate) fn transfer_timeout(profile_timeout: Duration, bytes: u64) -> Duration {
    let estimated_millis = bytes
        .saturating_mul(1_000)
        .div_ceil(MIN_TRANSFER_BYTES_PER_SECOND)
        .max(1);
    profile_timeout.max(Duration::from_millis(estimated_millis))
}

fn sleep_for_poll(deadline: Instant) -> Result<(), Error> {
    thread::sleep(remaining_operation(deadline)?.min(Duration::from_millis(300)));
    Ok(())
}

fn body_error_is_timeout(error: &std::io::Error) -> bool {
    error
        .get_ref()
        .and_then(|source| source.downcast_ref::<reqwest::Error>())
        .is_some_and(reqwest::Error::is_timeout)
}

fn map_body_error(error: std::io::Error, otherwise: impl FnOnce(std::io::Error) -> Error) -> Error {
    if body_error_is_timeout(&error) {
        Error::Timeout
    } else {
        otherwise(error)
    }
}

#[derive(Deserialize)]
struct Envelope {
    result: Option<Value>,
    /// The upload endpoint answers with the created item at the top level
    /// instead of inside `result`.
    item: Option<Value>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct StatusPayload {
    status: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrinterState {
    Idle,
    Printing,
    Paused,
    Error,
    Unknown,
}

impl PrinterState {
    /// Matches the lowercase wire form used by the JSON envelope.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Printing => "printing",
            Self::Paused => "paused",
            Self::Error => "error",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Temperature {
    pub current_celsius: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_celsius: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Temperatures {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle: Option<Temperature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed: Option<Temperature>,
    // Read-only: no portable target is reported by either backend.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chamber: Option<Temperature>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TemperatureKind {
    Nozzle,
    Bed,
    Chamber,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolPosition {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemperatureControl {
    pub kind: TemperatureKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<ToolPosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_celsius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_celsius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_celsius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_celsius: Option<f64>,
    pub controllable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FanKind {
    Parts,
    Auxiliary,
    Hotend,
    Exhaust,
    Chamber,
    Mainboard,
    Heat,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FanMode {
    Manual,
    Auto,
    Off,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanControl {
    pub kind: FanKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_percent: Option<u8>,
    pub mode: FanMode,
    pub minimum_percent: u8,
    pub maximum_percent: u8,
    pub controllable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LightKind {
    Lamp,
    Work,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LightMode {
    On,
    Off,
    Flashing,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LightControl {
    pub kind: LightKind,
    pub mode: LightMode,
    pub controllable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlInventory {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub temperatures: BTreeMap<String, TemperatureControl>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fans: BTreeMap<String, FanControl>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub lights: BTreeMap<String, LightControl>,
}

impl ControlInventory {
    pub fn is_empty(&self) -> bool {
        self.temperatures.is_empty() && self.fans.is_empty() && self.lights.is_empty()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Job {
    pub name: String,
    pub id: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub percent: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preparation_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_layer: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_layers: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StatusError {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recoverable: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StatusWarning {
    pub code: &'static str,
    pub message: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HmsSeverity {
    Error,
    Warning,
    Notification,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmsEvent {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide_url: Option<String>,
    pub raw_code: String,
    pub severity: HmsSeverity,
    pub alert: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeEstimates {
    pub elapsed_seconds: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_seconds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_seconds: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wifi {
    pub signal_dbm: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintMeta {
    pub file_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_diameter: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plate_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plate_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub print_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_position: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_total: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timelapse {
    pub recording: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GcodePosition {
    pub z_mm: f64,
    pub current_line: i64,
    pub total_lines: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmsTray {
    /// Rack bypass input, for monitoring only until dispatch is qualified.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub virtual_slot_id: Option<u32>,
    pub slot: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub present: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tray_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tray_info_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag_uid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_percent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_grams: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_grams_estimate: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nominal_weight_grams: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_advance_k: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_advance_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_temp_min: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_temp_max: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmsUnit {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub humidity_percent: Option<f64>,
    /// Presentation scale: 1 is dry, 5 is wet, opposite to the wire index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub humidity_index: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub humidity_range: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub humidity_level: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drying: Option<AmsDrying>,
    pub trays: Vec<AmsTray>,
}

/// Drying phase from bits 4-7 of the AMS `info` word (Bambu Studio
/// `DevFilaSystem`). `PrdTesting` (7) and future values read as `Unknown`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DryingStatus {
    Off,
    Checking,
    Drying,
    Cooling,
    Stopping,
    Error,
    HeatOutOfControl,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DryingSetting {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament: Option<String>,
    pub temperature_c: u16,
    pub hours: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmsDrying {
    pub status: DryingStatus,
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes_remaining: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting: Option<DryingSetting>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocked_reasons: Vec<&'static str>,
    pub controllable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ActiveFilament {
    None,
    Tray {
        #[serde(rename = "trayIndex")]
        tray_index: i32,
    },
    External {
        #[serde(rename = "unitId", skip_serializing_if = "Option::is_none")]
        unit_id: Option<u32>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmsData {
    pub units: Vec<AmsUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_filament: Option<ActiveFilament>,
}

/// Driver-specific status payload. Mirrors the Go `extensions["bambu-lan"]`
/// object so JSON consumers see the same shape.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BambuExtension {
    /// Marketing name for the model Melt identified, which is not
    /// necessarily the one configured on the profile. Resolved from the
    /// serial prefix and the configured string: a status exchange makes no
    /// `get_version` call, so the firmware rungs are unavailable here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ams: Option<AmsData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sd_card_state: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emmc_storage: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extruder_count: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mqtt_alive_supported: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_transport: Option<String>,
    #[serde(rename = "reportedIP", skip_serializing_if = "Option::is_none")]
    pub reported_ip: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hms: Vec<HmsEvent>,
    /// True when this firmware reports fans under `device.airduct`, which
    /// selects the `set_fan` command family over legacy `M106` g-code.
    #[serde(skip_serializing_if = "is_false")]
    pub airduct_fans: bool,
    /// Extruder currently feeding the nozzle: 0 is right, 1 is left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_extruder: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub airduct: Option<Airduct>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotend_rack: Option<HotendRack>,
    /// Firmware that reports `cfg`/`fun`/`aux`/`stat` takes the
    /// `set_extrusion_length` command; older firmware takes `G0 E` g-code.
    #[serde(skip)]
    pub extrusion_command: bool,
}

/// Air-duct mode selection as Bambu Studio offers it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Airduct {
    /// 0 cooling, 1 heating, 3 full cooling.
    pub mode: i64,
    pub modes: Vec<i64>,
    /// Cooling-mode filtration; absent when the printer lacks the switch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotendRack {
    /// `rowA`, `rowB`, `home`, or `unknown`.
    pub position: &'static str,
    pub busy: bool,
    pub reading: bool,
    pub hotends: Vec<Hotend>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hotend {
    /// Rack slot 0-5; absent for a hotend mounted on an extruder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extruder: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
    /// `standard`, `highFlow`, `uFlow`, or `eFlow`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow: Option<&'static str>,
    /// `stainlessSteel`, `hardenedSteel`, or `tungstenCarbide`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub print_seconds: Option<u64>,
    /// `ok`, `error`, or `unknown`.
    pub state: &'static str,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl BambuExtension {
    pub fn is_empty(&self) -> bool {
        self.detected_model.is_none()
            && self.ams.is_none()
            && self.sd_card_state.is_none()
            && self.emmc_storage.is_none()
            && self.extruder_count.is_none()
            && self.mqtt_alive_supported.is_none()
            && self.status_transport.is_none()
            && self.reported_ip.is_none()
            && self.hms.is_empty()
            && !self.airduct_fans
            && self.active_extruder.is_none()
            && self.airduct.is_none()
            && self.hotend_rack.is_none()
            && !self.extrusion_command
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Extensions {
    #[serde(rename = "bambu-lan", skip_serializing_if = "Option::is_none")]
    pub bambu_lan: Option<BambuExtension>,
}

impl Extensions {
    pub fn is_empty(&self) -> bool {
        self.bambu_lan.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: PrinterState,
    /// The last job ran to completion (Bambu `FINISH`, Klipper `complete`).
    /// A cancelled job reads as `Idle` too; this is what tells them apart.
    // ponytail: one in-process bit for the completion notification, kept off
    // the wire. Reporting how a job ended needs a job outcome model.
    #[serde(skip)]
    pub job_completed: bool,
    pub temperatures: Option<Temperatures>,
    pub job: Option<Job>,
    pub progress: Option<Progress>,
    pub errors: Vec<StatusError>,
    pub warnings: Vec<StatusWarning>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fans: BTreeMap<String, u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_estimates: Option<TimeEstimates>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wifi: Option<Wifi>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub lights: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "ControlInventory::is_empty")]
    pub controls: ControlInventory,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub print_meta: Option<PrintMeta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage_code: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timelapse: Option<Timelapse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gcode_position: Option<GcodePosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firmware_version: Option<String>,
    #[serde(skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

impl Status {
    /// Drops the fields Go only emits for `--detailed`, so the default
    /// envelope keeps the same shape as the reference implementation.
    pub fn without_extended(mut self) -> Self {
        self.fans.clear();
        self.lights.clear();
        self.controls = ControlInventory::default();
        self.time_estimates = None;
        self.speed_level = None;
        self.wifi = None;
        self.print_meta = None;
        self.stage = None;
        self.stage_code = None;
        self.timelapse = None;
        self.gcode_position = None;
        self.firmware_version = None;
        self.extensions = Extensions::default();
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRoot {
    pub name: &'static str,
    pub description: &'static str,
    pub writable: bool,
    // Keep these keys present and null when capacity is unavailable.
    pub capacity_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub metadata: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileEntryType {
    File,
    Directory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileMediaType {
    Model,
    Timelapse,
    Video,
    Other,
}

#[must_use]
pub fn infer_file_media_type(path: &str) -> FileMediaType {
    let normalized = path.to_ascii_lowercase();
    if normalized.contains("timelapse") {
        FileMediaType::Timelapse
    } else if [".3mf", ".gcode", ".stl", ".obj"]
        .iter()
        .any(|extension| normalized.ends_with(extension))
    {
        FileMediaType::Model
    } else if [".mp4", ".avi", ".mkv", ".mov"]
        .iter()
        .any(|extension| normalized.ends_with(extension))
    {
        FileMediaType::Video
    } else {
        FileMediaType::Other
    }
}

impl FileEntryType {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub root: &'static str,
    pub path: String,
    pub device_path: String,
    #[serde(rename = "type")]
    pub entry_type: FileEntryType,
    pub media_type: FileMediaType,
    pub size_bytes: Option<i64>,
    pub modified_at: Option<String>,
    pub metadata: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct FileList {
    pub entries: Vec<FileEntry>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MotionState {
    Accepted,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MotionResult {
    pub state: MotionState,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemperatureTargets {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_celsius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed_celsius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chamber_celsius: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TemperatureResult {
    pub targets: TemperatureTargets,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FanResult {
    pub fan: String,
    #[serde(rename = "speedPercent")]
    pub speed_percent: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LightState {
    On,
    Off,
}

impl LightState {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "on" => Some(Self::On),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LightResult {
    pub light: String,
    pub state: LightState,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum DryingRequest {
    #[serde(rename_all = "camelCase")]
    Start {
        temperature_c: u16,
        hours: u16,
        filament: Option<String>,
    },
    Stop,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DryingResult {
    pub ams_id: u32,
    pub active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedResult {
    pub speed_profile: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct JobResult {
    pub state: PrinterState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn letter(self) -> char {
        match self {
            Self::X => 'X',
            Self::Y => 'Y',
            Self::Z => 'Z',
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JogDelta {
    pub x_millimeters: Option<f64>,
    pub y_millimeters: Option<f64>,
    pub z_millimeters: Option<f64>,
    pub feedrate_mm_per_min: u16,
}

#[derive(Deserialize)]
struct DirectoryListing {
    #[serde(default)]
    dirs: Vec<Value>,
    #[serde(default)]
    files: Vec<Value>,
}

impl Status {
    fn from_objects(status: BTreeMap<String, Value>) -> Self {
        let state = map_state(&status);
        let (temperatures, mut warnings) = map_temperatures(&status);
        let (progress, progress_warning) = map_progress(&status);
        if let Some(warning) = progress_warning {
            warnings.push(warning);
        }
        let active = matches!(state, PrinterState::Printing | PrinterState::Paused);
        let fans = map_fans(&status);
        let controls = portable_control_inventory(&temperatures, &fans);

        Self {
            state,
            job_completed: object(&status, "print_stats")
                .and_then(|object| string(object, "state"))
                .is_some_and(|state| state.eq_ignore_ascii_case("complete")),
            temperatures,
            job: active.then(|| map_job(&status)).flatten(),
            progress: active.then_some(progress).flatten(),
            errors: map_errors(&status, state),
            warnings,
            fans,
            // Klipper exposes no portable equivalent for the extended Bambu
            // telemetry, matching the reference implementation.
            time_estimates: None,
            speed_level: None,
            wifi: None,
            lights: BTreeMap::new(),
            controls,
            print_meta: None,
            stage: None,
            stage_code: None,
            timelapse: None,
            gcode_position: None,
            firmware_version: None,
            extensions: Extensions::default(),
        }
    }
}

fn portable_control_inventory(
    temperatures: &Option<Temperatures>,
    fans: &BTreeMap<String, u8>,
) -> ControlInventory {
    let mut inventory = ControlInventory::default();
    let mut add_temperature =
        |id: &str, kind: TemperatureKind, value: Option<&Temperature>, controllable| {
            if let Some(value) = value {
                inventory.temperatures.insert(
                    id.to_owned(),
                    TemperatureControl {
                        kind,
                        position: None,
                        current_celsius: Some(value.current_celsius),
                        target_celsius: value.target_celsius,
                        minimum_celsius: None,
                        maximum_celsius: None,
                        controllable,
                    },
                );
            }
        };
    let temperatures = temperatures.as_ref();
    add_temperature(
        "nozzle",
        TemperatureKind::Nozzle,
        temperatures.and_then(|temperatures| temperatures.nozzle.as_ref()),
        true,
    );
    add_temperature(
        "bed",
        TemperatureKind::Bed,
        temperatures.and_then(|temperatures| temperatures.bed.as_ref()),
        true,
    );
    add_temperature(
        "chamber",
        TemperatureKind::Chamber,
        temperatures.and_then(|temperatures| temperatures.chamber.as_ref()),
        false,
    );
    inventory.fans.extend(fans.iter().map(|(id, speed)| {
        (
            id.clone(),
            FanControl {
                kind: if id == "partCooling" {
                    FanKind::Parts
                } else {
                    FanKind::Unknown
                },
                speed_percent: Some(*speed),
                mode: FanMode::Manual,
                minimum_percent: 0,
                maximum_percent: 100,
                controllable: id == "partCooling",
            },
        )
    }));
    inventory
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

fn moonraker_path(device_path: &str) -> String {
    if device_path == "/" {
        "gcodes".into()
    } else {
        format!("gcodes/{}", device_path.trim_start_matches('/'))
    }
}

fn under_device_path(entry_path: &str, requested_path: &str) -> bool {
    requested_path == "/"
        || entry_path == requested_path
        || entry_path
            .strip_prefix(requested_path)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn file_entry_from_list_item(value: &Value) -> Option<FileEntry> {
    let object = value.as_object()?;
    let path = object.get("path")?.as_str()?;
    file_entry(path, object, FileEntryType::File)
}

fn file_entry_from_directory_item(
    value: &Value,
    parent: &str,
    directory: bool,
) -> Option<FileEntry> {
    let object = value.as_object()?;
    let key = if directory { "dirname" } else { "filename" };
    let path = object
        .get(key)
        .and_then(Value::as_str)
        .map(|name| format!("{}/{}", parent.trim_end_matches('/'), name))
        .or_else(|| {
            object
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })?;
    file_entry(
        &path,
        object,
        if directory {
            FileEntryType::Directory
        } else {
            FileEntryType::File
        },
    )
}

fn file_entry(
    raw_path: &str,
    object: &Map<String, Value>,
    entry_type: FileEntryType,
) -> Option<FileEntry> {
    let path = normalize_device_path(raw_path.strip_prefix("gcodes/").unwrap_or(raw_path)).ok()?;
    let name = path.rsplit('/').next()?.to_owned();
    if name.is_empty() {
        return None;
    }
    let size_bytes = (entry_type == FileEntryType::File)
        .then(|| object.get("size").and_then(json_i64))
        .flatten();
    let modified_at = object
        .get("modified")
        .and_then(json_i64)
        .and_then(|seconds| OffsetDateTime::from_unix_timestamp(seconds).ok())
        .and_then(|time| time.format(&Rfc3339).ok());
    let media_type = infer_file_media_type(&path);
    Some(FileEntry {
        name,
        root: "gcodes",
        device_path: format!("gcodes:{path}"),
        path,
        entry_type,
        media_type,
        size_bytes,
        modified_at,
        metadata: BTreeMap::new(),
    })
}

fn json_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| {
            value
                .as_f64()
                .filter(|value| value.is_finite())
                .map(|value| value as i64)
        })
        .or_else(|| value.as_str()?.parse().ok())
}

fn validate_temperature_targets(targets: &TemperatureTargets) -> Result<(), Error> {
    validate_temperature(targets.nozzle_celsius, 300.0)?;
    validate_temperature(targets.bed_celsius, 120.0)
}

fn validate_temperature(value: Option<f64>, maximum: f64) -> Result<(), Error> {
    if value.is_some_and(|value| !value.is_finite() || !(0.0..=maximum).contains(&value)) {
        return Err(Error::InvalidTemperatureTarget);
    }
    Ok(())
}

fn validate_jog(delta: &JogDelta) -> Result<(), Error> {
    if delta.feedrate_mm_per_min == 0 || delta.feedrate_mm_per_min > 24_000 {
        return Err(Error::InvalidJog);
    }
    for distance in [
        delta.x_millimeters,
        delta.y_millimeters,
        delta.z_millimeters,
    ] {
        if distance
            .is_some_and(|distance| !distance.is_finite() || !(-10.0..=10.0).contains(&distance))
        {
            return Err(Error::InvalidJog);
        }
    }
    Ok(())
}

fn speed_percent(profile: &str) -> Option<u16> {
    match profile {
        "silent" => Some(20),
        "standard" => Some(100),
        "sport" => Some(150),
        "ludicrous" => Some(300),
        _ => None,
    }
}

fn map_state(status: &BTreeMap<String, Value>) -> PrinterState {
    match object(status, "webhooks")
        .and_then(|object| string(object, "state"))
        .map(|state| state.to_ascii_lowercase())
        .as_deref()
    {
        Some("shutdown" | "error") => return PrinterState::Error,
        // Klipper is still starting. `print_stats` already answers `standby`,
        // but nothing can be commanded yet.
        Some("startup") => return PrinterState::Unknown,
        _ => {}
    }

    match object(status, "print_stats")
        .and_then(|object| string(object, "state"))
        .map(|state| state.to_ascii_lowercase())
        .as_deref()
    {
        Some("printing") => PrinterState::Printing,
        Some("paused") => PrinterState::Paused,
        Some("error" | "shutdown") => PrinterState::Error,
        Some("complete" | "standby" | "ready" | "cancelled" | "canceled") => PrinterState::Idle,
        _ => PrinterState::Unknown,
    }
}

fn map_temperatures(
    status: &BTreeMap<String, Value>,
) -> (Option<Temperatures>, Vec<StatusWarning>) {
    let (nozzle, nozzle_incomplete) = heater(status, "extruder");
    let (bed, bed_incomplete) = heater(status, "heater_bed");
    if nozzle.is_none() && bed.is_none() {
        return (
            None,
            vec![StatusWarning {
                code: "temperature_data_unavailable",
                message: "temperature data unavailable",
            }],
        );
    }

    let mut warnings = Vec::new();
    if nozzle_incomplete {
        warnings.push(StatusWarning {
            code: "temperature_data_unavailable",
            message: "nozzle temperature reading unavailable",
        });
    }
    if bed_incomplete {
        warnings.push(StatusWarning {
            code: "temperature_data_unavailable",
            message: "bed temperature reading unavailable",
        });
    }
    (
        Some(Temperatures {
            nozzle,
            bed,
            chamber: None,
        }),
        warnings,
    )
}

fn heater(status: &BTreeMap<String, Value>, name: &str) -> (Option<Temperature>, bool) {
    let Some(object) = object(status, name) else {
        return (None, false);
    };
    let current = number(object, "temperature");
    let target = number(object, "target");
    (
        current.map(|current_celsius| Temperature {
            current_celsius,
            target_celsius: target,
        }),
        current.is_none() && target.is_some(),
    )
}

fn map_progress(status: &BTreeMap<String, Value>) -> (Option<Progress>, Option<StatusWarning>) {
    let Some(progress) =
        object(status, "virtual_sdcard").and_then(|object| number(object, "progress"))
    else {
        return (
            None,
            Some(StatusWarning {
                code: "progress_unavailable",
                message: "progress unavailable",
            }),
        );
    };
    let percent = (progress * 100.0).round().clamp(0.0, 100.0) as u8;
    let info = object(status, "print_stats")
        .and_then(|object| object.get("info"))
        .and_then(Value::as_object);
    (
        Some(Progress {
            percent,
            preparation_percent: None,
            current_layer: info.and_then(|info| unsigned(info, "current_layer")),
            total_layers: info.and_then(|info| unsigned(info, "total_layer")),
        }),
        None,
    )
}

fn map_job(status: &BTreeMap<String, Value>) -> Option<Job> {
    let name = object(status, "print_stats")?
        .get("filename")?
        .as_str()?
        .to_owned();
    (!name.is_empty()).then(|| Job {
        id: synthetic_job_id(&name),
        name,
    })
}

fn map_errors(status: &BTreeMap<String, Value>, state: PrinterState) -> Vec<StatusError> {
    if state != PrinterState::Error {
        return Vec::new();
    }
    let message = object(status, "webhooks")
        .filter(|object| {
            string(object, "state").is_some_and(|state| {
                matches!(state.to_ascii_lowercase().as_str(), "shutdown" | "error")
            })
        })
        .and_then(|object| string(object, "state_message"))
        .and_then(first_line)
        .or_else(|| {
            object(status, "print_stats")
                .and_then(|object| string(object, "message"))
                .and_then(first_line)
        })
        .unwrap_or_else(|| "printer reported an error state".to_owned());
    vec![StatusError {
        code: "printer_error",
        message,
        translations: BTreeMap::new(),
        guide_url: None,
        raw_code: None,
        image_id: None,
        recoverable: None,
    }]
}

fn map_fans(status: &BTreeMap<String, Value>) -> BTreeMap<String, u8> {
    let Some(speed) = object(status, "fan").and_then(|object| number(object, "speed")) else {
        return BTreeMap::new();
    };
    if !(0.0..=1.0).contains(&speed) {
        return BTreeMap::new();
    }
    BTreeMap::from([("partCooling".to_owned(), (speed * 100.0).round() as u8)])
}

fn object<'a>(status: &'a BTreeMap<String, Value>, name: &str) -> Option<&'a Map<String, Value>> {
    status.get(name)?.as_object()
}

fn string(object: &Map<String, Value>, name: &str) -> Option<String> {
    object.get(name)?.as_str().map(str::to_owned)
}

fn number(object: &Map<String, Value>, name: &str) -> Option<f64> {
    let value = object.get(name)?;
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn unsigned(object: &Map<String, Value>, name: &str) -> Option<u32> {
    number(object, name).and_then(|value| (value >= 0.0).then_some(value as u32))
}

fn first_line(message: String) -> Option<String> {
    let message = message.lines().next()?.trim();
    (!message.is_empty()).then(|| message.to_owned())
}

fn synthetic_job_id(name: &str) -> String {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in name.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("klipper-{hash:x}")
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use super::*;

    #[test]
    fn profile_validation_normalizes_the_moonraker_base_url() {
        let profile = Profile::new("http://printer.local/api/", false, DEFAULT_TIMEOUT).unwrap();
        assert_eq!(profile.base_url().as_str(), "http://printer.local:7125/api");
        for (host, base_url) in [
            ("printer.local", "http://printer.local:7125/"),
            ("printer.local:80", "http://printer.local/"),
            ("http://printer.local:80/api", "http://printer.local/api"),
            ("http://[::1]", "http://[::1]:7125/"),
            ("http://[::1]:80", "http://[::1]/"),
        ] {
            let profile = Profile::new(host, false, DEFAULT_TIMEOUT).unwrap();
            assert_eq!(profile.base_url().as_str(), base_url, "{host}");
        }

        for host in [
            "",
            "ftp://printer.local",
            "https://user@printer.local",
            "printer.local?x=1",
        ] {
            assert!(
                Profile::new(host, false, DEFAULT_TIMEOUT).is_err(),
                "{host}"
            );
        }
    }

    #[test]
    fn firmware_update_status_reports_current_and_available_klipper_software() {
        let (current_host, request, current_server) = server(
            r#"{"result":{"version_info":{"klipper":{"version":"v0.13.0","remote_version":"v0.13.0","current_hash":"abc","remote_hash":"abc","is_valid":true,"commits_behind":[]}}}}"#,
        );
        let current = Client::new(Profile::new(&current_host, false, DEFAULT_TIMEOUT).unwrap())
            .unwrap()
            .firmware_update_status(None, false)
            .unwrap();
        assert_eq!(current.availability, FirmwareUpdateAvailability::Current);
        assert_eq!(
            current.components[0].kind,
            FirmwareUpdateComponentKind::PrinterSoftware
        );
        let request = request.recv().unwrap();
        assert!(request.starts_with("GET "));
        assert!(request.contains("/machine/update/status"));
        current_server.join().unwrap();

        let (available_host, _request, available_server) = server(
            r#"{"result":{"version_info":{"klipper":{"version":"v0.12.0","remote_version":"v0.13.0","current_hash":"abc","remote_hash":"def","is_valid":true,"commits_behind":[{"sha":"def"}]}}}}"#,
        );
        let available = Client::new(Profile::new(&available_host, false, DEFAULT_TIMEOUT).unwrap())
            .unwrap()
            .firmware_update_status(None, false)
            .unwrap();
        assert_eq!(
            available.availability,
            FirmwareUpdateAvailability::Available
        );
        assert_eq!(
            available.components[0].available_version.as_deref(),
            Some("v0.13.0")
        );
        available_server.join().unwrap();
    }

    #[test]
    fn firmware_update_status_is_unsupported_without_a_klipper_entry() {
        let (host, _request, server) = server(r#"{"result":{"version_info":{"moonraker":{}}}}"#);
        let report = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap())
            .unwrap()
            .firmware_update_status(None, false)
            .unwrap();

        assert_eq!(report.availability, FirmwareUpdateAvailability::Unsupported);
        assert_eq!(report.issues[0].code, "klipperUpdateUnavailable");
        server.join().unwrap();
    }

    #[test]
    fn firmware_update_refresh_targets_only_klipper() {
        let (host, requests, server) = scripted_server(vec![
            r#"{"result":{"version_info":{"klipper":{"version":"v1","remote_version":"v2","is_valid":true}}}}"#,
        ]);
        let report = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap())
            .unwrap()
            .firmware_update_status(Some("secret"), true)
            .unwrap();

        assert_eq!(report.availability, FirmwareUpdateAvailability::Available);
        let request = requests.recv().unwrap();
        assert!(request.starts_with("POST "));
        assert!(request.contains("/machine/update/refresh "));
        assert!(request.to_ascii_lowercase().contains("x-api-key: secret"));
        assert!(request.ends_with(r#"{"name":"klipper"}"#));
        server.join().unwrap();
    }

    #[test]
    fn firmware_update_status_prefers_hashes_and_rejects_warning_states() {
        let hash_authoritative = serde_json::json!({"version_info":{"klipper":{
            "version":"v1", "remote_version":"v2",
            "current_hash":"same", "remote_hash":"same", "is_valid":true
        }}});
        assert_eq!(
            moonraker_update_report(&hash_authoritative).availability,
            FirmwareUpdateAvailability::Current
        );

        let ahead = serde_json::json!({"version_info":{"klipper":{
            "version":"v0.13.0-2-gabc", "remote_version":"v0.13.0",
            "current_hash":"local", "remote_hash":"upstream", "is_valid":true,
            "commits_behind":[], "commits_behind_count":0
        }}});
        assert_eq!(
            moonraker_update_report(&ahead).availability,
            FirmwareUpdateAvailability::Current
        );

        let warned = serde_json::json!({"version_info":{"klipper":{
            "version":"v1", "remote_version":"v2",
            "is_valid":true, "warnings":["detached repository"]
        }}});
        assert_eq!(
            moonraker_update_report(&warned).availability,
            FirmwareUpdateAvailability::Unknown
        );
    }

    #[test]
    fn firmware_update_refresh_has_a_specific_busy_error() {
        let (host, _requests, server) = scripted_server(vec![
            r#"__503__{"error":{"code":503,"message":"Server is busy, cannot perform refresh"}}"#,
        ]);
        let error = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap())
            .unwrap()
            .firmware_update_status(None, true)
            .unwrap_err();

        assert!(matches!(error, Error::UpdateRefreshRejected));
        server.join().unwrap();
    }

    #[test]
    fn refused_requests_carry_the_reason_klipper_gives() {
        let (host, _requests, server) = scripted_server(vec![
            r#"__400__{"error":{"code":400,"message":"{'error': 'WebRequestError', 'message': 'Must home axis first: 10.000 0.000 0.000 [0.000]'}","traceback":"Traceback (most recent call last)"}}"#,
        ]);
        let error = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap())
            .unwrap()
            .speed_set(None, "standard")
            .unwrap_err();

        server.join().unwrap();
        assert!(matches!(
            error,
            Error::HttpStatus(StatusCode::BAD_REQUEST, Some(reason))
                if reason == "Must home axis first: 10.000 0.000 0.000 [0.000]"
        ));
    }

    #[test]
    fn refusal_reasons_are_one_bounded_line_without_control_characters() {
        for (message, reason) in [
            ("Klippy Host not connected", "Klippy Host not connected"),
            (
                r#"{'error': 'WebRequestError', 'message': "Extrude below minimum temp\nSee the 'min_extrude_temp' config option for details"}"#,
                "Extrude below minimum temp",
            ),
            ("  bad\x1b[31m\u{7} reply\r\nsecond line", "bad[31m reply"),
        ] {
            assert_eq!(bounded_reason(message).as_deref(), Some(reason));
        }
        assert_eq!(bounded_reason(" \n"), None);
        assert_eq!(
            bounded_reason(&"é".repeat(MAX_ERROR_REASON_BYTES)).map(|reason| reason.len()),
            Some(MAX_ERROR_REASON_BYTES)
        );
    }

    #[derive(Debug, Default)]
    struct RecordingTracer(std::sync::Mutex<Vec<crate::trace::TraceEvent>>);

    impl crate::trace::ProtocolTracer for RecordingTracer {
        fn record(&self, event: crate::trace::TraceEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    #[test]
    fn a_tracer_attached_to_the_profile_records_the_status_request_and_response() {
        let (host, _request, server) = server(r#"{"result":{"status":{}}}"#);
        let tracer = std::sync::Arc::new(RecordingTracer::default());
        let profile = Profile::new(&host, false, DEFAULT_TIMEOUT)
            .unwrap()
            .with_tracer(tracer.clone());
        let client = Client::new(profile).unwrap();

        client.status(None).unwrap();
        server.join().unwrap();

        let events = tracer.0.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].transport, "http");
        assert!(events[0].label.starts_with("GET printer/objects/query"));
        assert_eq!(events[1].outcome.as_deref(), Some("200"));
    }

    #[test]
    fn status_queries_moonraker_with_the_api_key_and_maps_typed_fields() {
        let (host, request, server) = server(
            r#"{"result":{"status":{"print_stats":{"state":"printing","filename":"cube.gcode","info":{"current_layer":42,"total_layer":120}},"virtual_sdcard":{"progress":0.605},"extruder":{"temperature":212.5,"target":220},"heater_bed":{"temperature":59.5,"target":60},"fan":{"speed":0.605}}}}"#,
        );
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let status = client.status(Some("secret-key")).unwrap();

        let request = request.recv().unwrap();
        server.join().unwrap();
        assert!(request.starts_with("GET /printer/objects/query?"));
        assert!(request.contains("webhooks=&"));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("x-api-key: secret-key\r\n")
        );
        assert_eq!(status.state, PrinterState::Printing);
        assert_eq!(status.job.unwrap().name, "cube.gcode");
        assert_eq!(status.progress.unwrap().percent, 61);
        assert_eq!(
            status
                .temperatures
                .as_ref()
                .unwrap()
                .nozzle
                .as_ref()
                .unwrap()
                .current_celsius,
            212.5
        );
        assert_eq!(status.fans["partCooling"], 61);
        assert!(status.controls.temperatures["nozzle"].controllable);
        assert_eq!(status.controls.fans["partCooling"].kind, FanKind::Parts);
        assert!(status.controls.fans["partCooling"].controllable);
    }

    #[test]
    fn status_reports_missing_data_and_hides_a_terminal_job() {
        let (host, _request, server) = server(
            r#"{"result":{"status":{"print_stats":{"state":"complete","filename":"cube.gcode"},"virtual_sdcard":{"progress":1},"extruder":{"target":210}}}}"#,
        );
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let status = client.status(None).unwrap();

        server.join().unwrap();
        assert_eq!(status.state, PrinterState::Idle);
        assert!(status.job.is_none() && status.progress.is_none());
        assert!(status.temperatures.is_none());
        assert_eq!(
            status.warnings,
            vec![StatusWarning {
                code: "temperature_data_unavailable",
                message: "temperature data unavailable",
            },]
        );
    }

    #[test]
    fn only_a_completed_job_reports_completion() {
        let (host, _requests, server) = scripted_server(vec![
            r#"{"result":{"status":{"print_stats":{"state":"complete"}}}}"#,
            r#"{"result":{"status":{"print_stats":{"state":"cancelled"}}}}"#,
            r#"{"result":{"status":{"print_stats":{"state":"standby"}}}}"#,
        ]);
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        for completed in [true, false, false] {
            let status = client.status(None).unwrap();
            assert_eq!(status.state, PrinterState::Idle);
            assert_eq!(status.job_completed, completed);
        }
        server.join().unwrap();
    }

    #[test]
    fn classifies_file_media_without_frontend_specific_rules() {
        assert_eq!(
            infer_file_media_type("cube.gcode.3mf"),
            FileMediaType::Model
        );
        assert_eq!(
            infer_file_media_type("/timelapse/2026-08-03.mp4"),
            FileMediaType::Timelapse
        );
        assert_eq!(
            infer_file_media_type("camera/clip.mp4"),
            FileMediaType::Video
        );
        assert_eq!(infer_file_media_type("notes.txt"), FileMediaType::Other);
    }

    #[test]
    fn status_reports_the_klipper_error_reason() {
        let (host, _request, server) = server(
            r#"{"result":{"status":{"webhooks":{"state":"shutdown","state_message":" "},"print_stats":{"state":"error","message":"Move out of range\nMore detail"}}}}"#,
        );
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let status = client.status(None).unwrap();

        server.join().unwrap();
        assert_eq!(
            status.errors,
            vec![StatusError {
                code: "printer_error",
                message: "Move out of range".into(),
                translations: BTreeMap::new(),
                guide_url: None,
                raw_code: None,
                image_id: None,
                recoverable: None,
            }]
        );
    }

    #[test]
    fn klipper_that_is_still_starting_is_not_idle() {
        let (host, _request, server) = server(
            r#"{"result":{"status":{"webhooks":{"state":"startup","state_message":"Printer is not ready"},"print_stats":{"state":"standby"}}}}"#,
        );
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let status = client.status(None).unwrap();

        server.join().unwrap();
        assert_eq!(status.state, PrinterState::Unknown);
        assert!(status.errors.is_empty());
    }

    #[test]
    fn file_requests_reject_path_traversal_before_contacting_the_printer() {
        let profile = Profile::new("http://127.0.0.1:9", false, DEFAULT_TIMEOUT).unwrap();
        let client = Client::new(profile).unwrap();

        for path in ["/../moonraker.conf", "/unsafe\nname.gcode"] {
            assert!(
                matches!(
                    client.file_list(None, path, false),
                    Err(Error::InvalidDevicePath)
                ),
                "{path:?}"
            );
        }
    }

    #[test]
    fn file_paths_are_percent_encoded_per_segment() {
        let (host, requests, server) = scripted_server(vec!["G28\n", r#"{"result":{}}"#]);
        let base = format!("{host}/proxy");
        let client = Client::new(Profile::new(&base, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        client
            .download_to(None, "/50%ABS/é part#1?.gcode", &mut Vec::new())
            .unwrap();
        client
            .delete_file(None, "/%2e%2e/config/printer.cfg")
            .unwrap();

        server.join().unwrap();
        assert!(
            requests
                .recv()
                .unwrap()
                .starts_with("GET /proxy/server/files/gcodes/50%25ABS/%C3%A9%20part%231%3F.gcode")
        );
        assert!(
            requests
                .recv()
                .unwrap()
                .starts_with("DELETE /proxy/server/files/gcodes/%252e%252e/config/printer.cfg")
        );
    }

    #[test]
    fn file_listing_uses_the_gcodes_root_without_exposing_parent_paths() {
        let (host, requests, server) = scripted_server(vec![
            r#"{"result":{"dirs":[{"dirname":"models"}],"files":[{"filename":"cube.gcode","size":12,"modified":1700000000}]}}"#,
        ]);
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let listing = client.file_list(Some("api-key"), "/", false).unwrap();

        server.join().unwrap();
        let request = requests.recv().unwrap();
        assert!(request.starts_with("GET /server/files/directory?path=gcodes "));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("x-api-key: api-key\r\n")
        );
        assert_eq!(listing.entries.len(), 2);
        assert_eq!(listing.entries[0].device_path, "gcodes:/cube.gcode");
        assert_eq!(listing.entries[1].device_path, "gcodes:/models");
        assert_eq!(listing.entries[0].size_bytes, Some(12));
    }

    #[test]
    fn file_listing_hides_dot_entries_but_upload_still_sees_them() {
        let directory = r#"{"result":{"dirs":[{"dirname":".thumbs"},{"dirname":"models"}],"files":[{"filename":".cube.gcode","size":12}]}}"#;
        let (host, _requests, server) = scripted_server(vec![directory, directory]);
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let listing = client.file_list(None, "/", false).unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let upload = client.upload_file(None, &source, "/.cube.gcode", false);

        server.join().unwrap();
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].device_path, "gcodes:/models");
        assert!(matches!(upload, Err(Error::FileAlreadyExists)));
    }

    #[test]
    fn skip_named_object_checks_inventory_and_confirms_exclusion() {
        let (host, requests, server) = scripted_server(vec![
            r#"{"result":{"status":{"print_stats":{"state":"printing"},"exclude_object":{"objects":[{"name":"BRACKET_1"}],"excluded_objects":[]}}}}"#,
            r#"{"result":"ok"}"#,
            r#"{"result":{"status":{"print_stats":{"state":"printing"},"exclude_object":{"excluded_objects":["BRACKET_1"]}}}}"#,
        ]);
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();
        assert!(matches!(
            client.job_skip_object(None, "BAD\nG28"),
            Err(Error::Unsupported(_))
        ));
        client.job_skip_object(None, "BRACKET_1").unwrap();
        server.join().unwrap();
        assert!(requests.recv().unwrap().contains("exclude_object"));
        assert!(
            requests
                .recv()
                .unwrap()
                .contains("script=EXCLUDE_OBJECT+NAME%3DBRACKET_1")
        );
        assert!(requests.recv().unwrap().contains("exclude_object"));
    }

    #[test]
    fn jog_restores_the_previous_gcode_state_even_when_the_move_is_refused() {
        let jog = JogDelta {
            x_millimeters: Some(1.0),
            feedrate_mm_per_min: 1500,
            ..JogDelta::default()
        };
        let (host, requests, server) = scripted_server(vec![
            r#"{"result":"ok"}"#,
            r#"__400__{"error":{"code":400,"message":"Must home axis first"}}"#,
            r#"{"result":"ok"}"#,
        ]);
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let accepted = client.motion_jog(None, jog).unwrap();
        let refused = client.motion_jog(None, jog);

        server.join().unwrap();
        let script = "script=SAVE_GCODE_STATE+NAME%3D_melt_jog%0AG91%0AG1+X1.000+F1500%0ARESTORE_GCODE_STATE+NAME%3D_melt_jog ";
        assert_eq!(accepted.state, MotionState::Accepted);
        assert!(requests.recv().unwrap().contains(script));
        assert!(matches!(
            refused,
            Err(Error::HttpStatus(StatusCode::BAD_REQUEST, _))
        ));
        assert!(requests.recv().unwrap().contains(script));
        assert!(
            requests
                .recv()
                .unwrap()
                .contains("script=RESTORE_GCODE_STATE+NAME%3D_melt_jog ")
        );
    }

    #[test]
    fn upload_checks_the_destination_before_streaming_a_regular_file() {
        let (host, requests, server) = scripted_server(vec![
            r#"{"result":{"dirs":[],"files":[]}}"#,
            r#"__201__{"item":{"path":"copy.toml","root":"gcodes"},"print_started":false,"print_queued":false,"action":"create_file"}"#,
        ]);
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let expected_size = std::fs::metadata(&source).unwrap().len();

        let copied = client
            .upload_file(None, &source, "/copy.toml", false)
            .unwrap();

        server.join().unwrap();
        let preflight = requests.recv().unwrap();
        let upload = requests.recv().unwrap();
        assert_eq!(copied, expected_size);
        assert!(preflight.starts_with("GET /server/files/directory?path=gcodes "));
        assert!(upload.starts_with("POST /server/files/upload "));
        assert!(
            upload
                .to_ascii_lowercase()
                .contains("content-type: multipart/form-data; boundary=")
        );
    }

    #[test]
    fn temperature_set_checks_the_heater_then_reads_back_the_target() {
        let (host, requests, server) = scripted_server(vec![
            r#"{"result":{"status":{"extruder":{"temperature":25,"target":0}}}}"#,
            r#"{"result":"ok"}"#,
            r#"{"result":{"status":{"extruder":{"temperature":25,"target":215}}}}"#,
        ]);
        let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

        let result = client
            .temperature_set(
                None,
                TemperatureTargets {
                    nozzle_celsius: Some(215.0),
                    ..TemperatureTargets::default()
                },
            )
            .unwrap();

        server.join().unwrap();
        let available = requests.recv().unwrap();
        let command = requests.recv().unwrap();
        let acknowledged = requests.recv().unwrap();
        assert_eq!(result.targets.nozzle_celsius, Some(215.0));
        assert!(available.starts_with("GET /printer/objects/query?extruder= "));
        assert!(command.contains("script=M104+S215"));
        assert!(acknowledged.starts_with("GET /printer/objects/query?extruder= "));
    }

    #[test]
    fn fan_set_confirms_the_speed_klipper_reports_for_the_fan_configuration() {
        let config = r#"{"result":{"status":{"configfile":{"settings":{"fan":{"max_power":0.8,"off_below":0.2}}}}}}"#;
        for (percent, command, reported) in [
            (
                100,
                "script=M106+S255",
                r#"{"result":{"status":{"fan":{"speed":0.8}}}}"#,
            ),
            (
                10,
                "script=M106+S26",
                r#"{"result":{"status":{"fan":{"speed":0.0}}}}"#,
            ),
        ] {
            let (host, requests, server) =
                scripted_server(vec![config, r#"{"result":"ok"}"#, reported]);
            let client = Client::new(Profile::new(&host, false, DEFAULT_TIMEOUT).unwrap()).unwrap();

            let result = client.fan_set(None, "partCooling", percent).unwrap();

            server.join().unwrap();
            assert_eq!(result.speed_percent, percent);
            assert!(
                requests
                    .recv()
                    .unwrap()
                    .starts_with("GET /printer/objects/query?configfile=settings ")
            );
            assert!(requests.recv().unwrap().contains(command));
        }
    }

    #[test]
    fn confirmation_loops_do_not_start_requests_after_the_operation_deadline() {
        type ConfirmationOperation = fn(&Client) -> Result<(), Error>;
        let cases: [(&str, ConfirmationOperation); 4] = [
            (
                r#"{"result":{"status":{"print_stats":{"state":"standby"}}}}"#,
                |client| {
                    client
                        .wait_for_state(None, PrinterState::Printing)
                        .map(|_| ())
                },
            ),
            (
                r#"{"result":{"status":{"extruder":{"temperature":25}}}}"#,
                |client| {
                    client
                        .wait_for_temperature_target(None, "extruder")
                        .map(|_| ())
                },
            ),
            (r#"{"result":{"status":{"fan":{"speed":0}}}}"#, |client| {
                client.wait_for_fan_speed(None, 1.0)
            }),
            (
                r#"{"result":{"status":{"gcode_move":{"speed_factor":1}}}}"#,
                |client| client.wait_for_speed_factor(None, 200),
            ),
        ];

        for (body, operation) in cases {
            let (host, _request, server) = server(body);
            let profile = Profile::new(&host, false, Duration::from_millis(40)).unwrap();
            let client = Client::new(profile).unwrap();
            let started = Instant::now();

            assert!(matches!(operation(&client), Err(Error::Timeout)));
            assert!(started.elapsed() < Duration::from_millis(120));
            server.join().unwrap();
        }
    }

    #[test]
    fn homing_and_print_control_wait_for_klipper_beyond_the_profile_timeout() {
        type LongOperation = fn(&Client) -> Result<(), Error>;
        let cases: [(Vec<&'static str>, LongOperation); 3] = [
            (vec![r#"__slow__{"result":"ok"}"#], |client| {
                client.motion_home(None, &[Axis::X]).map(|_| ())
            }),
            (
                vec![
                    r#"__slow__{"result":"ok"}"#,
                    r#"{"result":{"status":{"print_stats":{"state":"paused"}}}}"#,
                ],
                |client| client.job_pause(None).map(|_| ()),
            ),
            (
                vec![
                    r#"__slow__{"result":"ok"}"#,
                    r#"{"result":{"status":{"print_stats":{"state":"printing"}}}}"#,
                ],
                |client| client.job_resume(None).map(|_| ()),
            ),
        ];

        for (bodies, operation) in cases {
            let (host, _requests, server) = scripted_server(bodies);
            let profile = Profile::new(&host, false, Duration::from_millis(250)).unwrap();
            let client = Client::new(profile).unwrap();

            operation(&client).unwrap();
            server.join().unwrap();
        }
    }

    #[test]
    fn profile_request_timeout_is_classified_as_timeout() {
        let (host, server) = stalling_server();
        let profile = Profile::new(&host, false, Duration::from_millis(20)).unwrap();
        let client = Client::new(profile).unwrap();

        assert!(matches!(client.status(None), Err(Error::Timeout)));
        server.join().unwrap();
    }

    #[test]
    fn status_timeout_override_is_classified_as_timeout() {
        let (host, server) = stalling_server();
        let profile = Profile::new(&host, false, Duration::from_secs(2)).unwrap();
        let client = Client::new(profile).unwrap();

        assert!(matches!(
            client.status_with_timeout(None, Duration::from_millis(20)),
            Err(Error::Timeout)
        ));
        server.join().unwrap();
    }

    #[test]
    fn response_body_timeout_is_classified_and_traced_as_timeout() {
        let (host, server) = body_stalling_server();
        let tracer = std::sync::Arc::new(RecordingTracer::default());
        let profile = Profile::new(&host, false, Duration::from_millis(20))
            .unwrap()
            .with_tracer(tracer.clone());
        let client = Client::new(profile).unwrap();

        assert!(matches!(client.status(None), Err(Error::Timeout)));
        server.join().unwrap();

        let events = tracer.0.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].outcome.as_deref(), Some("timeout"));
    }

    #[test]
    fn stalled_download_and_upload_use_transfer_timeouts() {
        let (download_host, download_server) = body_stalling_server();
        let download_profile =
            Profile::new(&download_host, false, Duration::from_millis(20)).unwrap();
        let download_client = Client::new(download_profile).unwrap();
        let mut destination = Vec::new();
        assert!(matches!(
            download_client.download_to(None, "/cube.gcode", &mut destination),
            Err(Error::Timeout)
        ));
        download_server.join().unwrap();

        let (upload_host, upload_server) = stalling_upload_server();
        let upload_profile = Profile::new(&upload_host, false, Duration::from_millis(20)).unwrap();
        let upload_client = Client::new(upload_profile).unwrap();
        let mut source = tempfile::NamedTempFile::new().unwrap();
        source.write_all(b"G28\n").unwrap();
        assert!(matches!(
            upload_client.upload_file(None, source.path(), "/cube.gcode", false),
            Err(Error::Timeout)
        ));
        upload_server.join().unwrap();
    }

    #[test]
    fn download_outlasting_the_timeout_succeeds_while_data_keeps_arriving() {
        const CHUNK: &[u8] = &[b'G'; 64];
        let (host, server) = trickling_server(CHUNK, 6, Duration::from_millis(100));
        let profile = Profile::new(&host, false, Duration::from_millis(400)).unwrap();
        let client = Client::new(profile).unwrap();
        let mut destination = Vec::new();
        let started = Instant::now();

        let bytes = client
            .download_to(None, "/cube.gcode", &mut destination)
            .unwrap();

        server.join().unwrap();
        assert!(started.elapsed() > Duration::from_millis(400));
        assert_eq!(bytes, 6 * 64);
        assert_eq!(destination, CHUNK.repeat(6));
    }

    fn stalling_server() -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(100));
        });
        (host, server)
    }

    fn body_stalling_server() -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            stream.flush().unwrap();
            thread::sleep(Duration::from_millis(100));
        });
        (host, server)
    }

    fn trickling_server(
        chunk: &'static [u8],
        chunks: usize,
        gap: Duration,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                chunk.len() * chunks
            )
            .unwrap();
            for _ in 0..chunks {
                thread::sleep(gap);
                stream.write_all(chunk).unwrap();
                stream.flush().unwrap();
            }
        });
        (host, server)
    }

    fn stalling_upload_server() -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut preflight, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = preflight.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..read]);
            }
            let body = r#"{"result":{"dirs":[],"files":[]}}"#;
            write!(
                preflight,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            preflight.flush().unwrap();
            drop(preflight);

            let (_upload, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(100));
        });
        (host, server)
    }

    fn server(
        body: &'static str,
    ) -> (
        String,
        std::sync::mpsc::Receiver<String>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let (sender, request) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..read]);
            }
            sender.send(String::from_utf8(request).unwrap()).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        (host, request, server)
    }

    fn scripted_server(
        bodies: Vec<&'static str>,
    ) -> (
        String,
        std::sync::mpsc::Receiver<String>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let (sender, requests) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            for body in bodies {
                let (status, body) = ["201 Created", "400 Bad Request", "503 Service Unavailable"]
                    .into_iter()
                    .find_map(|status| {
                        let body = body.strip_prefix(&format!("__{}__", &status[..3]))?;
                        Some((status, body))
                    })
                    .unwrap_or(("200 OK", body));
                let (delay, body) = body
                    .strip_prefix("__slow__")
                    .map_or((Duration::ZERO, body), |body| {
                        (Duration::from_millis(400), body)
                    });
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let read = stream.read(&mut chunk).unwrap();
                    request.extend_from_slice(&chunk[..read]);
                }
                let header_end = request
                    .windows(4)
                    .position(|window| window == b"\r\n\r\n")
                    .expect("request headers")
                    + 4;
                let content_length = String::from_utf8_lossy(&request[..header_end])
                    .lines()
                    .find_map(|line| {
                        line.split_once(':')
                            .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or_default();
                while request.len() - header_end < content_length {
                    let read = stream.read(&mut chunk).unwrap();
                    request.extend_from_slice(&chunk[..read]);
                }
                sender.send(String::from_utf8(request).unwrap()).unwrap();
                thread::sleep(delay);
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                // Chunked uploads keep sending after the response is written.
                // Half-closing and draining lets the peer finish, so the socket
                // shuts down with a FIN instead of resetting away the response.
                stream.flush().unwrap();
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let _ = std::io::copy(&mut stream, &mut std::io::sink());
            }
        });
        (host, requests, server)
    }
}
