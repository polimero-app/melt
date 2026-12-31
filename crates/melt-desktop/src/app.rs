// ponytail: desktop-only commands (slicers) stay compiled but unregistered on
// mobile; cfg-gating every helper they reach is churn until mobile diverges more.
#![cfg_attr(mobile, allow(dead_code))]

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Condvar, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use melt_core::{
    AppInfo,
    bambu::{CameraFrame, CameraFrameKind, CameraManager, CameraSubscription, PresenceCache},
    cameras::{self, StreamQuality},
    config::{Config, ConfigError, Profile, config_dir},
    diagnostics,
    drivers::{self, Capabilities, DriverError, Operation},
    firmware_updates::{FirmwareEvidenceSource, FirmwareUpdateAvailability, FirmwareUpdateReport},
    keychain::{SERVICE, SecretError, SecretStore, SystemKeychain, account},
    monitor, moonraker,
    pool::ConnectionPool,
    preferences::{self, NotificationPreferences, PreferencesError, Slicer},
    profiles,
};
use openssl::rand::rand_bytes;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::{
    lifecycle::{Access, Change, Lifecycle, Permission},
    preview,
};

// Children of `app`, as they were of the old binary root, so they keep seeing its private items.
#[path = "plugs.rs"]
mod plugs;
#[path = "webrtc_camera.rs"]
mod webrtc_camera;

#[derive(Serialize)]
struct AppInfoResponse {
    #[serde(flatten)]
    info: AppInfo,
    platform: &'static str,
    features: Features,
}

/// What the interface may offer on this platform, so it hides what IPC refuses.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Features {
    discovery: bool,
    cameras: bool,
    plugs: bool,
    files: bool,
    firmware: bool,
    slicers: bool,
    system_notifications: bool,
    /// Android's library is one private folder; desktop can point it anywhere.
    library_folder: bool,
}

fn features(mobile: bool) -> Features {
    let on = |command: &str| !mobile || MOBILE_COMMANDS.contains(&command);
    Features {
        discovery: on("discover_printers"),
        cameras: on("camera_list"),
        plugs: on("plug_list"),
        files: on("library_files"),
        firmware: on("printer_firmware_updates"),
        slicers: on("detect_slicers"),
        system_notifications: true,
        library_folder: !mobile,
    }
}

#[tauri::command(async)]
fn app_info() -> AppInfoResponse {
    AppInfoResponse {
        info: melt_core::app_info(),
        platform: if cfg!(target_os = "android") {
            "android"
        } else {
            "desktop"
        },
        features: features(cfg!(mobile)),
    }
}

/// Errors cross the IPC boundary as stable codes so the interface can render
/// them in the user's language instead of English strings built in Rust.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandError {
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    operation: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl CommandError {
    fn new(code: &'static str) -> Self {
        Self {
            code,
            operation: None,
            state: None,
            detail: None,
        }
    }

    fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    fn of(code: &'static str, operation: Operation) -> Self {
        Self {
            code,
            operation: Some(operation_slug(operation)),
            state: None,
            detail: None,
        }
    }
}

#[derive(Default)]
struct PreferencesState {
    write_lock: Mutex<()>,
}

#[derive(Clone, Default)]
struct PresenceState {
    cache: Arc<Mutex<PresenceCache>>,
    scan_lock: Arc<Mutex<()>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreferencesResponse {
    notifications: NotificationPreferences,
    slicers: Vec<Slicer>,
    public_firmware_catalogue: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotificationPreferencesRequest {
    completion: bool,
    #[serde(default)]
    drying_completion: bool,
    failure: bool,
    disconnection: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SlicerRequest {
    name: String,
    path: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SlicerEnabledRequest {
    name: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FirmwareCataloguePreferencesRequest {
    public_firmware_catalogue: bool,
}

fn preferences_error(error: PreferencesError) -> CommandError {
    CommandError::new(match error {
        PreferencesError::UnsupportedVersion { .. } | PreferencesError::Malformed(_) => {
            "preferencesUnreadable"
        }
        PreferencesError::ConcurrentUpdate | PreferencesError::Io(_) => "preferencesUnwritable",
        PreferencesError::SlicerNameMissing => "slicerNameMissing",
        PreferencesError::SlicerPathMissing => "slicerPathMissing",
        PreferencesError::SlicerAlreadyExists => "slicerAlreadyExists",
        PreferencesError::SlicerNotFound => "slicerNotFound",
    })
}

fn preferences_response(mut preferences: preferences::Preferences) -> PreferencesResponse {
    preferences.slicers =
        preferences::merge_slicers(&preferences.slicers, &preferences::detect_slicers());
    PreferencesResponse {
        notifications: preferences.notifications,
        slicers: preferences.slicers,
        public_firmware_catalogue: preferences.public_firmware_catalogue,
    }
}

#[tauri::command(async)]
fn get_preferences() -> Result<PreferencesResponse, CommandError> {
    preferences::Preferences::load()
        .map(preferences_response)
        .map_err(preferences_error)
}

#[tauri::command(async)]
fn update_notification_preferences(
    request: NotificationPreferencesRequest,
    state: tauri::State<'_, PreferencesState>,
) -> Result<NotificationPreferences, CommandError> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| CommandError::new("preferencesUnwritable"))?;
    let dir = preferences::preferences_dir().map_err(preferences_error)?;
    let mut stored = preferences::Preferences::open(&dir).map_err(preferences_error)?;
    stored.notifications = NotificationPreferences {
        completion: request.completion,
        drying_completion: request.drying_completion,
        failure: request.failure,
        disconnection: request.disconnection,
    };
    stored.save(&dir).map_err(preferences_error)?;
    Ok(stored.notifications)
}

#[tauri::command(async)]
fn update_firmware_catalogue_preferences(
    request: FirmwareCataloguePreferencesRequest,
    state: tauri::State<'_, PreferencesState>,
) -> Result<bool, CommandError> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| CommandError::new("preferencesUnwritable"))?;
    let dir = preferences::preferences_dir().map_err(preferences_error)?;
    let mut stored = preferences::Preferences::open(&dir).map_err(preferences_error)?;
    stored.public_firmware_catalogue = request.public_firmware_catalogue;
    stored.save(&dir).map_err(preferences_error)?;
    Ok(stored.public_firmware_catalogue)
}

#[tauri::command(async)]
fn save_slicer(
    request: SlicerRequest,
    state: tauri::State<'_, PreferencesState>,
) -> Result<Vec<Slicer>, CommandError> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| CommandError::new("preferencesUnwritable"))?;
    let dir = preferences::preferences_dir().map_err(preferences_error)?;
    let mut stored = preferences::Preferences::open(&dir).map_err(preferences_error)?;
    stored
        .set_slicer(Slicer {
            name: request.name,
            path: request.path,
            enabled: request.enabled,
        })
        .map_err(preferences_error)?;
    stored.save(&dir).map_err(preferences_error)?;
    Ok(preferences::merge_slicers(
        &stored.slicers,
        &preferences::detect_slicers(),
    ))
}

#[tauri::command(async)]
fn set_slicer_enabled(
    request: SlicerEnabledRequest,
    state: tauri::State<'_, PreferencesState>,
) -> Result<Vec<Slicer>, CommandError> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| CommandError::new("preferencesUnwritable"))?;
    let dir = preferences::preferences_dir().map_err(preferences_error)?;
    let mut stored = preferences::Preferences::open(&dir).map_err(preferences_error)?;
    let slicer = stored
        .slicers
        .iter_mut()
        .find(|slicer| slicer.name.eq_ignore_ascii_case(request.name.trim()))
        .ok_or_else(|| CommandError::new("slicerNotFound"))?;
    slicer.enabled = request.enabled;
    stored.save(&dir).map_err(preferences_error)?;
    Ok(preferences::merge_slicers(
        &stored.slicers,
        &preferences::detect_slicers(),
    ))
}

#[tauri::command(async)]
fn remove_slicer(
    name: String,
    state: tauri::State<'_, PreferencesState>,
) -> Result<Vec<Slicer>, CommandError> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| CommandError::new("preferencesUnwritable"))?;
    let dir = preferences::preferences_dir().map_err(preferences_error)?;
    let mut stored = preferences::Preferences::open(&dir).map_err(preferences_error)?;
    stored.remove_slicer(&name).map_err(preferences_error)?;
    stored.save(&dir).map_err(preferences_error)?;
    Ok(preferences::merge_slicers(
        &stored.slicers,
        &preferences::detect_slicers(),
    ))
}

#[tauri::command(async)]
fn detect_slicers() -> Vec<Slicer> {
    preferences::detect_slicers()
}

fn unreadable_config() -> CommandError {
    CommandError::new("configUnreadable")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PrinterSummary {
    name: String,
    driver: String,
    host: String,
    serial: String,
    model: String,
    /// The marketing name resolved from the serial prefix and the configured
    /// model. Offline by construction: this command reads config and the
    /// presence cache only, so the firmware rungs are unavailable here.
    detected_model: String,
    timeout: String,
    insecure: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    presence: Option<PrinterPresenceSummary>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PrinterPresenceSummary {
    last_seen_unix_ms: u64,
    model: String,
    firmware: Option<String>,
    suggested_host: Option<String>,
}

struct DesktopPrinter {
    name: String,
    driver: drivers::Profile,
    access_code: Option<String>,
    tls_fingerprint: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PrinterCapabilities {
    name: String,
    capabilities: Capabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    bambu: Option<melt_core::bambu::RuntimeCapabilities>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CameraSnapshot {
    data_url: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CameraStream {
    viewer_id: String,
    url: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CameraH264Stream {
    viewer_id: String,
    url: String,
    codec: String,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct MonitorEntry {
    name: String,
    driver: String,
    status: Option<moonraker::Status>,
    error: Option<CommandError>,
    /// True when `status` is the last successful sample retained across a
    /// failed refresh rather than a result from the current attempt.
    stale: bool,
    connection_state: MonitorConnectionState,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_at: Option<String>,
}

/// A non-sensitive health check for the operating system credential store.
/// It deliberately returns no credential material; its purpose is to let the
/// interface distinguish a locked keychain from a printer that is unreachable.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeychainProbe {
    available: bool,
    reason: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum MonitorConnectionState {
    Connecting,
    Synchronizing,
    Live,
    Recovering,
    Offline,
}

const MONITOR_OFFLINE_AFTER: Duration = Duration::from_secs(30);

struct CachedMonitor {
    next_poll: Instant,
    sampled_at: Instant,
    started_at: Instant,
    observed_at: Option<Instant>,
    backoff: monitor::Backoff,
    /// Set while the network was unavailable: never serve this from cache,
    /// poll it again at once.
    invalidated: bool,
    entry: MonitorEntry,
}

#[derive(Clone, Default)]
struct MonitorState {
    entries: Arc<Mutex<BTreeMap<String, CachedMonitor>>>,
    previous: Arc<Mutex<HashMap<String, MonitorEntry>>>,
    pool: Arc<ConnectionPool>,
}

const FIRMWARE_UPDATE_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const FIRMWARE_UPDATE_STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct FirmwareUpdateEntry {
    profile: String,
    driver: String,
    report: FirmwareUpdateReport,
    sources: Vec<FirmwareSourceCheck>,
    checked_at: String,
    stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<CommandError>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum FirmwareSourceOutcome {
    Success,
    Empty,
    Failed,
    Disabled,
    Unsupported,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct FirmwareSourceCheck {
    source: FirmwareEvidenceSource,
    checked_at: String,
    outcome: FirmwareSourceOutcome,
    stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<CommandError>,
}

struct CachedFirmwareUpdate {
    checked_at: Instant,
    generation: u64,
    entry: FirmwareUpdateEntry,
}

#[derive(Clone, Default)]
struct FirmwareUpdateState {
    entries: Arc<Mutex<BTreeMap<String, CachedFirmwareUpdate>>>,
    pool: Arc<ConnectionPool>,
}

#[derive(Clone, Copy)]
enum CameraProxyFormat {
    Mjpeg,
    H264,
}

/// One live camera viewer. Dropping it stops its stream.
enum Viewer {
    // Held only for its Drop, which stops and joins the session.
    #[allow(dead_code)]
    WebRtc(webrtc_camera::Session),
    Proxy(Arc<AtomicBool>),
}

impl Drop for Viewer {
    fn drop(&mut self) {
        if let Self::Proxy(stop) = self {
            stop.store(true, Ordering::Release);
        }
    }
}

/// Live viewers by backend-issued id, so stopping one never touches another.
/// The shared upstream closes when its last viewer is gone.
#[derive(Clone, Default)]
struct CameraViewers(Arc<Mutex<HashMap<String, Viewer>>>);

impl CameraViewers {
    fn insert(&self, viewer: Viewer) -> Result<String, CommandError> {
        let mut token = [0_u8; 16];
        rand_bytes(&mut token).map_err(|_| CommandError::new("cameraPreviewUnavailable"))?;
        let id = hex(&token);
        self.lock().insert(id.clone(), viewer);
        Ok(id)
    }

    /// Stops one viewer, or every viewer with `None`. Viewers drop after
    /// unlocking because a WebRTC session joins its thread.
    fn stop(&self, id: Option<&str>) {
        let stopped: Vec<Viewer> = {
            let mut viewers = self.lock();
            match id {
                Some(id) => viewers.remove(id).into_iter().collect(),
                None => viewers.drain().map(|(_, viewer)| viewer).collect(),
            }
        };
        drop(stopped);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Viewer>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// `{"printer": name}` is always the printer's built-in feed;
/// `{"camera": name}` is an external camera profile.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum CameraSource {
    Printer(String),
    Camera(String),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CameraWebRtcAnswer {
    viewer_id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    sdp: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NotificationEvent {
    kind: &'static str,
    printer: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobActionRequest {
    name: String,
    action: String,
    #[serde(default)]
    device_path: Option<String>,
    #[serde(default)]
    options: melt_core::bambu::JobStartOptions,
    confirmed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemperatureRequest {
    name: String,
    #[serde(default)]
    temperature: Option<String>,
    #[serde(default)]
    target_celsius: Option<f64>,
    #[serde(default)]
    nozzle_celsius: Option<f64>,
    #[serde(default)]
    bed_celsius: Option<f64>,
    #[serde(default)]
    chamber_celsius: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FanRequest {
    name: String,
    fan: String,
    speed_percent: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TlsRefreshRequest {
    name: String,
    fingerprint: String,
    confirmed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JogRequest {
    name: String,
    x_millimeters: Option<f64>,
    y_millimeters: Option<f64>,
    z_millimeters: Option<f64>,
    #[serde(default = "default_feedrate")]
    feedrate_mm_per_min: u16,
}

fn default_feedrate() -> u16 {
    1500
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LightRequest {
    name: String,
    light: String,
    on: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AmsDryingRequest {
    name: String,
    ams_id: u32,
    drying: moonraker::DryingRequest,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceActionRequest {
    name: String,
    #[serde(flatten)]
    action: melt_core::bambu::DeviceAction,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpeedRequest {
    name: String,
    speed_profile: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileDownloadRequest {
    name: String,
    device_path: String,
    destination: String,
    #[serde(default)]
    transfer_id: Option<String>,
    #[serde(default)]
    total_bytes: Option<u64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TransferProgress {
    transfer_id: String,
    direction: &'static str,
    bytes_transferred: u64,
    total_bytes: Option<u64>,
    complete: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum TransferPhase {
    Active,
    Canceled,
    /// Exporting to the picked document: too late to cancel cleanly.
    Committed,
}

#[derive(Clone, Default)]
struct TransferState {
    transfers: Arc<Mutex<HashMap<String, TransferPhase>>>,
}

impl TransferState {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, TransferPhase>> {
        self.transfers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Keeps a cancel that arrived before the transfer started.
    fn start(&self, id: &str) {
        self.lock()
            .entry(id.to_owned())
            .or_insert(TransferPhase::Active);
    }

    fn cancel(&self, id: &str) -> Result<(), CommandError> {
        let mut transfers = self.lock();
        if transfers.get(id) == Some(&TransferPhase::Committed) {
            return Err(CommandError::new("transferFinishing"));
        }
        transfers.insert(id.to_owned(), TransferPhase::Canceled);
        Ok(())
    }

    fn is_canceled(&self, id: &str) -> bool {
        self.lock().get(id) == Some(&TransferPhase::Canceled)
    }

    /// Whether the transfer may be published; from here on it cannot be canceled.
    fn commit(&self, id: &str) -> bool {
        let mut transfers = self.lock();
        if transfers.get(id) == Some(&TransferPhase::Canceled) {
            return false;
        }
        transfers.insert(id.to_owned(), TransferPhase::Committed);
        true
    }

    fn finish(&self, id: &str) {
        self.lock().remove(id);
    }
}

/// Forgets a transfer however its command ends.
struct TransferRecord<'a>(&'a TransferState, &'a str);

impl Drop for TransferRecord<'_> {
    fn drop(&mut self) {
        self.0.finish(self.1);
    }
}

struct ProgressWriter<'a> {
    destination: &'a mut std::fs::File,
    app: tauri::AppHandle,
    state: TransferState,
    transfer_id: String,
    total_bytes: Option<u64>,
    transferred: u64,
    last_report: u64,
}

fn transfer_canceled() -> std::io::Error {
    // Not `Interrupted`: `io::copy` and `write_all` retry that forever.
    std::io::Error::other("transfer canceled")
}

impl std::io::Write for ProgressWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.state.is_canceled(&self.transfer_id) {
            return Err(transfer_canceled());
        }
        let written = self.destination.write(bytes)?;
        self.transferred += written as u64;
        if self.transferred.saturating_sub(self.last_report) >= 256 * 1024 {
            use tauri::Emitter;
            let _ = self.app.emit(
                "transfer-progress",
                TransferProgress {
                    transfer_id: self.transfer_id.clone(),
                    direction: "download",
                    bytes_transferred: self.transferred,
                    total_bytes: self.total_bytes,
                    complete: false,
                },
            );
            self.last_report = self.transferred;
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.destination.flush()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileListRequest {
    name: String,
    #[serde(default = "root_path")]
    path: String,
    #[serde(default)]
    search: String,
}

fn root_path() -> String {
    "/".to_owned()
}

/// The file library can browse anywhere on disk, so this only rejects
/// values that can't be a real path (empty, or containing a NUL byte, which
/// every OS filesystem API already refuses).
fn resolve_absolute_path(value: &str) -> Result<std::path::PathBuf, CommandError> {
    if value.is_empty() || value.contains('\0') {
        return Err(CommandError::new("libraryPathInvalid"));
    }
    std::fs::canonicalize(value).map_err(|_| CommandError::new("libraryUnavailable"))
}

/// Android keeps the whole library in one app-private folder and never
/// leaves it: no broad storage access, and paths are checked on every use.
fn mobile_library_root(app: &tauri::AppHandle) -> Result<std::path::PathBuf, CommandError> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::new("libraryUnavailable"))?
        .join("Library");
    std::fs::create_dir_all(&root).map_err(|_| CommandError::new("libraryUnavailable"))?;
    std::fs::canonicalize(root).map_err(|_| CommandError::new("libraryUnavailable"))
}

/// Imports and downloads are written here first and only published once
/// complete, so the library never lists a partial file. Hidden from listings
/// by its leading dot, and emptied at startup after a crash.
fn mobile_staging_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, CommandError> {
    let staging = mobile_library_root(app)?.join(".staging");
    std::fs::create_dir_all(&staging).map_err(|_| CommandError::new("libraryUnavailable"))?;
    Ok(staging)
}

/// A library path from the interface: confined to the library on Android,
/// any existing path on desktop.
fn library_path(app: &tauri::AppHandle, value: &str) -> Result<std::path::PathBuf, CommandError> {
    if cfg!(mobile) {
        let root = mobile_library_root(app)?;
        return crate::library::confine(&root, value)
            .ok_or_else(|| CommandError::new("libraryPathInvalid"));
    }
    resolve_absolute_path(value)
}

/// Where the file library opens when no explicit path is given: the last
/// folder the user browsed (persisted in preferences), falling back to a
/// `Melt` folder under the user's documents, created on first use.
fn default_library_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, CommandError> {
    if cfg!(mobile) {
        let root = mobile_library_root(app)?;
        if let Ok(preferences) = preferences::Preferences::load()
            && let Some(path) = preferences.library_path
            && let Some(resolved) = crate::library::confine(&root, &path)
            && resolved.is_dir()
        {
            return Ok(resolved);
        }
        return Ok(root);
    }
    if let Ok(preferences) = preferences::Preferences::load()
        && let Some(path) = preferences.library_path
        && let Ok(resolved) = resolve_absolute_path(&path)
        && resolved.is_dir()
    {
        return Ok(resolved);
    }
    let base = app
        .path()
        .document_dir()
        .map_err(|_| CommandError::new("libraryUnavailable"))?;
    let dir = base.join("Melt");
    std::fs::create_dir_all(&dir).map_err(|_| CommandError::new("libraryUnavailable"))?;
    Ok(dir)
}

/// Breadcrumb trail down to `path`, letting the UI jump to any ancestor
/// without the frontend having to parse OS-specific path separators itself.
/// It starts at the library folder when `path` is inside it, otherwise at the
/// filesystem root.
fn library_breadcrumbs(
    path: &std::path::Path,
    library_dir: &std::path::Path,
) -> Vec<LibraryBreadcrumb> {
    let mut breadcrumbs: Vec<LibraryBreadcrumb> = path
        .ancestors()
        .take_while(|ancestor| !path.starts_with(library_dir) || ancestor.starts_with(library_dir))
        .map(|ancestor| LibraryBreadcrumb {
            name: ancestor
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| ancestor.to_string_lossy().into_owned()),
            path: ancestor.to_string_lossy().into_owned(),
        })
        .collect();
    breadcrumbs.reverse();
    breadcrumbs
}

fn format_modified(modified: std::time::SystemTime) -> Option<String> {
    time::OffsetDateTime::from(modified)
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileUploadRequest {
    name: String,
    source: String,
    device_path: String,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrinterFileRequest {
    name: String,
    device_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilePreviewRequest {
    name: String,
    device_path: String,
    #[serde(default)]
    size_bytes: Option<i64>,
    #[serde(default)]
    modified_at: Option<String>,
}

/// The file library lives on the local machine, not on any printer, so this
/// only ever names a slicer and a path inside the library.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenWithSlicerRequest {
    path: String,
    slicer: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FilePreviewResponse {
    kind: &'static str,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryListRequest {
    /// Absolute path to browse; omitted (or empty) resolves to the last
    /// visited folder, or a default under the user's documents.
    #[serde(default)]
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryBreadcrumb {
    name: String,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryListResponse {
    path: String,
    parent: Option<String>,
    breadcrumbs: Vec<LibraryBreadcrumb>,
    entries: Vec<moonraker::FileEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryDeleteRequest {
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryAddRequest {
    source: String,
    directory: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryPreviewRequest {
    path: String,
    #[serde(default)]
    size_bytes: Option<i64>,
    #[serde(default)]
    modified_at: Option<String>,
    /// Renders at `preview::LARGE_SIZE` for the file preview dialog instead of
    /// the grid thumbnail size.
    #[serde(default)]
    large: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryPrintRequest {
    printer: String,
    path: String,
    #[serde(default)]
    plate: Option<u32>,
    #[serde(default)]
    display_name: Option<String>,
    /// Replace a file of the same name on the printer; the user confirmed it.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryInspectRequest {
    path: String,
}

impl Clone for FilePreviewResponse {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            data: self.data.clone(),
        }
    }
}

#[derive(Default)]
struct PreviewState {
    cache: Mutex<PreviewCache>,
}

/// Watches the folder the file library last listed, so the UI can re-list
/// it when something outside the app adds, removes or rewrites a file.
/// Replacing the watcher drops the previous one, which stops that watch.
#[derive(Default)]
struct LibraryWatchState {
    watcher: Mutex<Option<(std::path::PathBuf, notify::RecommendedWatcher)>>,
}

fn watch_library_dir(app: &tauri::AppHandle, directory: &std::path::Path) {
    let state = app.state::<LibraryWatchState>();
    let mut current = state
        .watcher
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if current
        .as_ref()
        .is_some_and(|(watched, _)| watched == directory)
    {
        return;
    }
    let emitter = app.clone();
    let path = directory.to_string_lossy().into_owned();
    let handler = move |event: notify::Result<notify::Event>| {
        // Reads don't change the listing, and a file being copied in emits
        // plenty of modify events; the UI debounces those into one re-list.
        if event.is_ok_and(|event| !event.kind.is_access()) {
            let _ = emitter.emit("library-changed", &path);
        }
    };
    // ponytail: best-effort, a folder that can't be watched still lists and
    // refreshes on navigation or the refresh button.
    *current = notify::recommended_watcher(handler)
        .and_then(|mut watcher| {
            notify::Watcher::watch(&mut watcher, directory, notify::RecursiveMode::NonRecursive)?;
            Ok(watcher)
        })
        .ok()
        .map(|watcher| (directory.to_path_buf(), watcher));
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SlicerProcessInfo {
    pid: u32,
    slicer: String,
    file_name: String,
}

struct ManagedSlicer {
    child: Arc<Mutex<std::process::Child>>,
    info: SlicerProcessInfo,
}

#[derive(Clone, Default)]
struct SlicerState {
    processes: Arc<Mutex<HashMap<u32, ManagedSlicer>>>,
}

#[derive(Default)]
struct PreviewCache {
    entries: HashMap<String, FilePreviewResponse>,
    order: VecDeque<String>,
    bytes: usize,
}

impl PreviewCache {
    const MAX_BYTES: usize = 64 * 1024 * 1024;

    fn get(&mut self, key: &str) -> Option<FilePreviewResponse> {
        let preview = self.entries.get(key)?.clone();
        self.order.retain(|entry| entry != key);
        self.order.push_back(key.to_owned());
        Some(preview)
    }

    fn insert(&mut self, key: String, preview: FilePreviewResponse) {
        if let Some(previous) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(previous.data.len());
        }
        self.order.retain(|entry| entry != &key);
        self.bytes += preview.data.len();
        self.entries.insert(key.clone(), preview);
        self.order.push_back(key);
        while self.bytes > Self::MAX_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(removed.data.len());
            }
        }
    }
}

const PREVIEW_CACHE_VERSION: &str = "model-previews-v4";

fn preview_cache_key(request: &FilePreviewRequest, printer_key: &str) -> String {
    format!(
        "{}:{}:{}:{}:{}",
        PREVIEW_CACHE_VERSION,
        printer_key,
        request.device_path,
        request.size_bytes.unwrap_or_default(),
        request.modified_at.as_deref().unwrap_or_default()
    )
}

/// Resolves the marketing model name without touching the network. Only the
/// serial-prefix and configured rungs are available offline; the firmware
/// rungs need an authenticated `get_version`, which the settings list does
/// not make. An unrecognized value is returned verbatim rather than blanked,
/// so a printer this build has no table row for is still named.
fn detected_model_name(profile: &melt_core::config::Profile) -> String {
    if profile.driver != "bambu-lan" {
        return profile.model.clone();
    }
    melt_core::bambu::detect(&profile.serial, &profile.model, &Default::default())
        .identity
        .display_name()
        .to_owned()
}

#[tauri::command(async)]
fn configured_printers(
    state: tauri::State<'_, PresenceState>,
) -> Result<Vec<PrinterSummary>, CommandError> {
    let presence = state
        .cache
        .lock()
        .map_err(|_| CommandError::new("monitorUnavailable"))?;
    Config::load()
        .map(|config| {
            config
                .sorted_profiles()
                .into_iter()
                .map(|profile| {
                    let observed = presence.get(&profile.profile.serial);
                    let detected_model = detected_model_name(&profile.profile);
                    PrinterSummary {
                        name: profile.name,
                        driver: profile.profile.driver,
                        host: profile.profile.host,
                        detected_model,
                        serial: profile.profile.serial,
                        model: profile.profile.model,
                        timeout: profile.profile.timeout,
                        insecure: profile.profile.insecure,
                        presence: observed.map(|observed| PrinterPresenceSummary {
                            last_seen_unix_ms: observed.last_seen_unix_ms,
                            model: observed.model.clone(),
                            firmware: observed.firmware.clone(),
                            suggested_host: observed.suggested_host.clone(),
                        }),
                    }
                })
                .collect()
        })
        .map_err(|_| unreadable_config())
}

#[tauri::command(async)]
fn registered_drivers() -> Vec<drivers::DriverInfo> {
    drivers::registered().to_vec()
}

#[tauri::command(async)]
fn discover_printers(
    state: tauri::State<'_, PresenceState>,
) -> Result<Vec<melt_core::bambu::DiscoveredPrinter>, CommandError> {
    let session = network_session().ok_or_else(network_unavailable)?;
    let _scan = state
        .scan_lock
        .lock()
        .map_err(|_| CommandError::new("discoveryFailed"))?;
    if !network_session_is(session) {
        return Err(network_unavailable());
    }
    let discovered = melt_core::bambu::discover(melt_core::bambu::DISCOVERY_WINDOW)
        .map_err(|_| CommandError::new("discoveryFailed"))?;
    if !network_session_is(session) {
        return Err(network_unavailable());
    }
    update_presence_cache(&state, &discovered, Duration::from_secs(60));
    Ok(discovered)
}

#[tauri::command(async)]
fn printer_capabilities(
    name: String,
    state: tauri::State<'_, MonitorState>,
) -> Result<PrinterCapabilities, CommandError> {
    let generation = state.pool.lifecycle_generation();
    let config = Config::load().map_err(|_| unreadable_config())?;
    let profile = config
        .get_profile(&name.to_ascii_lowercase())
        .ok_or_else(|| CommandError::new("profileNotFound"))?;
    let driver = drivers::profile(profile).map_err(|_| CommandError::new("profileInvalid"))?;
    let mut bambu = driver.bambu_runtime_capabilities();
    if bambu.is_some() {
        let kind = driver.driver();
        let discovered = access_code(&profile.driver, &name, kind)
            .and_then(|access_code| {
                tls_fingerprint(&profile.driver, &name, kind, profile.insecure)
                    .map(|fingerprint| (access_code, fingerprint))
            })
            .ok()
            .and_then(|(access_code, fingerprint)| {
                // Not after a suspend that cleared the pool meanwhile.
                state
                    .pool
                    .with_current_generation(generation, |pool| {
                        pool.bambu_runtime_capabilities(
                            &name,
                            &driver,
                            access_code.as_deref(),
                            fingerprint.as_deref(),
                        )
                    })?
                    .ok()
                    .flatten()
            });
        if discovered.is_some() {
            bambu = discovered;
        }
    }
    if let Some(runtime) = bambu.as_mut()
        && let Ok(entries) = state.entries.lock()
        && let Some(extension) = entries
            .get(&name.to_ascii_lowercase())
            .and_then(|cached| cached.entry.status.as_ref())
            .and_then(|status| status.extensions.bambu_lan.as_ref())
    {
        if let Some(count) = extension.extruder_count {
            runtime.extruder_count = Some(count);
        }
        runtime.mqtt_alive_supported = extension
            .mqtt_alive_supported
            .or(runtime.mqtt_alive_supported);
        if extension.ams.is_some() {
            runtime.ams_supported = Some(true);
        }
        if extension.emmc_storage == Some(true) {
            runtime.storage_transport = melt_core::bambu::StorageTransport::Tunnel6000;
            if !runtime
                .storage_volumes
                .contains(&melt_core::bambu::StorageVolume::Emmc)
            {
                runtime
                    .storage_volumes
                    .push(melt_core::bambu::StorageVolume::Emmc);
            }
        }
    }
    if let Some(runtime) = bambu.as_mut()
        && let Ok(entries) = state.entries.lock()
        && let Some(version) = entries
            .get(&name.to_ascii_lowercase())
            .and_then(|cached| cached.entry.status.as_ref())
            .and_then(|status| status.firmware_version.clone())
    {
        runtime.firmware_version = Some(version);
    }
    Ok(PrinterCapabilities {
        name,
        capabilities: driver.capabilities(),
        bambu,
    })
}

#[tauri::command(async)]
fn monitored_printers(
    state: tauri::State<'_, MonitorState>,
) -> Result<Vec<MonitorEntry>, CommandError> {
    collect_monitored_printers(&state)
}

/// Returns the last persisted monitoring payload for immediate UI paint.
/// The frontend requests this after registering its event listener so the
/// startup snapshot cannot be lost before the webview is ready.
#[tauri::command(async)]
fn cached_monitoring() -> Option<serde_json::Value> {
    load_status_cache().map(stale_snapshot)
}

/// A reading from an earlier run is history, not live state: show it as
/// reconnecting until the monitor observes the printer again.
fn stale_snapshot(mut cached: serde_json::Value) -> serde_json::Value {
    for entry in cached.as_array_mut().into_iter().flatten() {
        let Some(entry) = entry.as_object_mut() else {
            continue;
        };
        entry.insert("stale".into(), true.into());
        if entry
            .get("connectionState")
            .and_then(|state| state.as_str())
            == Some("live")
        {
            entry.insert("connectionState".into(), "recovering".into());
        }
    }
    cached
}

/// The network went away (backgrounded, permission lost, or Wi-Fi dropped).
/// Drops pooled sessions so Bambu MQTT servicing ends and late results are
/// discarded by generation, and keeps the last readings only as stale ones
/// that bypass the UI cache and retry backoff on the next poll. Returns the
/// stale snapshot for the interface.
fn suspend_monitoring(state: &MonitorState) -> Vec<MonitorEntry> {
    state.pool.clear();
    let now = Instant::now();
    let Ok(mut entries) = state.entries.lock() else {
        return Vec::new();
    };
    entries
        .values_mut()
        .map(|cached| {
            cached.invalidated = true;
            cached.next_poll = now;
            cached.backoff = monitor::Backoff::new(monitor::DEFAULT_INTERVAL);
            cached.entry.stale = true;
            if cached.entry.connection_state == MonitorConnectionState::Live {
                cached.entry.connection_state = MonitorConnectionState::Recovering;
            }
            cached.entry.clone()
        })
        .collect()
}

#[tauri::command(async)]
fn cached_firmware_updates(
    state: tauri::State<'_, FirmwareUpdateState>,
) -> Result<Vec<FirmwareUpdateEntry>, CommandError> {
    let generation = state.pool.lifecycle_generation();
    let entries = state
        .entries
        .lock()
        .map_err(|_| CommandError::new("firmwareUpdatesUnavailable"))?;
    Ok(entries
        .values()
        .filter(|cached| cached.generation == generation)
        .map(current_firmware_entry)
        .collect())
}

#[tauri::command(async)]
fn printer_firmware_updates(
    name: String,
    refresh: bool,
    app: tauri::AppHandle,
    state: tauri::State<'_, FirmwareUpdateState>,
    presence: tauri::State<'_, PresenceState>,
) -> Result<FirmwareUpdateEntry, CommandError> {
    let config = Config::load().map_err(|_| unreadable_config())?;
    let normalized = name.to_ascii_lowercase();
    let profile = config
        .get_profile(&normalized)
        .ok_or_else(|| CommandError::new("profileNotFound"))?
        .clone();
    let profile = profile_with_observed_model(profile, &presence);
    if !refresh && let Some(entry) = fresh_firmware_entry(&state, &normalized) {
        return Ok(entry);
    }
    // Both a passive load and an explicit refresh follow the persisted
    // source preference, so a LAN-only setup never contacts Bambu from this
    // command. `printer_public_firmware_catalogue` is the one-shot opt-in.
    check_firmware_updates(&state, &app, normalized, profile, refresh, None)
}

/// Performs a one-shot public catalogue check without changing the persisted
/// source preference. This gives users a direct way to request external
/// evidence from the firmware screen when the optional source is disabled.
#[tauri::command(async)]
fn printer_public_firmware_catalogue(
    name: String,
    app: tauri::AppHandle,
    state: tauri::State<'_, FirmwareUpdateState>,
    presence: tauri::State<'_, PresenceState>,
) -> Result<FirmwareUpdateEntry, CommandError> {
    let config = Config::load().map_err(|_| unreadable_config())?;
    let normalized = name.to_ascii_lowercase();
    let profile = config
        .get_profile(&normalized)
        .ok_or_else(|| CommandError::new("profileNotFound"))?
        .clone();
    let profile = profile_with_observed_model(profile, &presence);
    check_firmware_updates(&state, &app, normalized, profile, true, Some(true))
}

/// Fills in a model the profile does not carry, so a public-catalogue lookup
/// is possible for a printer that was never given one by hand. Detection from
/// the TLS-bound serial is preferred; an unauthenticated discovery broadcast
/// is the fallback, for a model this build has no table row for.
fn profile_with_observed_model(mut profile: Profile, presence: &PresenceState) -> Profile {
    if !profile.model.trim().is_empty() || profile.serial.trim().is_empty() {
        return profile;
    }
    let detected = melt_core::bambu::detect(&profile.serial, "", &Default::default());
    if detected.identity.canonical != melt_core::bambu::CanonicalModel::Unknown {
        profile.model = detected.identity.display_name().to_owned();
        return profile;
    }
    if let Ok(cache) = presence.cache.lock()
        && let Some(observed) = cache.get(&profile.serial)
        && !observed.model.trim().is_empty()
    {
        profile.model = observed.model.clone();
    }
    profile
}

fn fresh_firmware_entry(state: &FirmwareUpdateState, name: &str) -> Option<FirmwareUpdateEntry> {
    let generation = state.pool.lifecycle_generation();
    let entries = state.entries.lock().ok()?;
    let cached = entries.get(&name.to_ascii_lowercase())?;
    (cached.generation == generation && cached.checked_at.elapsed() <= FIRMWARE_UPDATE_CACHE_TTL)
        .then(|| current_firmware_entry(cached))
}

fn current_firmware_entry(cached: &CachedFirmwareUpdate) -> FirmwareUpdateEntry {
    let mut entry = cached.entry.clone();
    entry.stale |= cached.checked_at.elapsed() > FIRMWARE_UPDATE_STALE_AFTER;
    entry
}

fn firmware_source_checks(
    report: &FirmwareUpdateReport,
    checked_at: &str,
    public_enabled: bool,
) -> Vec<FirmwareSourceCheck> {
    let source_seen = |source: FirmwareEvidenceSource| report.evidence_sources.contains(&source);
    let failed = |code: &str| report.issues.iter().any(|issue| issue.code == code);
    let make = |source: FirmwareEvidenceSource,
                enabled: bool,
                failed_code: Option<&str>,
                unsupported_code: Option<&str>| {
        FirmwareSourceCheck {
            source,
            checked_at: checked_at.to_owned(),
            outcome: if !enabled {
                FirmwareSourceOutcome::Disabled
            } else if unsupported_code.is_some_and(failed)
                || report.availability == FirmwareUpdateAvailability::Unsupported
            {
                FirmwareSourceOutcome::Unsupported
            } else if source_seen(source) {
                FirmwareSourceOutcome::Success
            } else if failed_code.is_some_and(failed) {
                FirmwareSourceOutcome::Failed
            } else {
                FirmwareSourceOutcome::Empty
            },
            stale: false,
            error: failed_code
                .filter(|code| enabled && failed(code))
                .map(|_| CommandError::new("firmwareSourceUnavailable")),
        }
    };
    match report.source {
        melt_core::firmware_updates::FirmwareUpdateSource::BambuMqtt => vec![
            make(FirmwareEvidenceSource::BambuLanInventory, true, None, None),
            make(
                FirmwareEvidenceSource::BambuLanAdvertisement,
                true,
                None,
                None,
            ),
            make(
                FirmwareEvidenceSource::BambuLanHistory,
                true,
                Some("historyUnavailable"),
                None,
            ),
            make(
                FirmwareEvidenceSource::BambuPublicCatalogue,
                public_enabled,
                Some("publicCatalogueUnavailable"),
                Some("publicCatalogueUnsupportedModel"),
            ),
        ],
        melt_core::firmware_updates::FirmwareUpdateSource::MoonrakerUpdateManager => vec![make(
            FirmwareEvidenceSource::MoonrakerUpdateManager,
            true,
            None,
            None,
        )],
    }
}

/// A firmware check admitted in `generation`, refused before it connects if a
/// suspend or profile change cleared the pool since (reading credentials can
/// take a while); a clear waits for a check already under way.
#[allow(clippy::too_many_arguments)]
fn firmware_report_if_current(
    pool: &ConnectionPool,
    generation: u64,
    name: &str,
    driver: &drivers::Profile,
    access_code: Option<&str>,
    fingerprint: Option<&str>,
    refresh: bool,
    public_catalogue: bool,
) -> Option<Result<FirmwareUpdateReport, drivers::DriverError>> {
    pool.with_current_generation(generation, |pool| {
        pool.firmware_update_status_with_sources(
            name,
            driver,
            access_code,
            fingerprint,
            refresh,
            true,
            public_catalogue,
        )
    })
}

fn check_firmware_updates(
    state: &FirmwareUpdateState,
    app: &tauri::AppHandle,
    name: String,
    profile: Profile,
    refresh: bool,
    public_catalogue_override: Option<bool>,
) -> Result<FirmwareUpdateEntry, CommandError> {
    let generation = state.pool.lifecycle_generation();
    let driver = drivers::profile(&profile).map_err(|_| CommandError::new("profileInvalid"))?;
    let kind = driver.driver();
    let access_code = access_code(&profile.driver, &name, kind)?;
    let fingerprint = tls_fingerprint(&profile.driver, &name, kind, profile.insecure)?;
    let public_catalogue = public_catalogue_override.unwrap_or_else(|| {
        preferences::Preferences::load()
            .map(|settings| settings.public_firmware_catalogue)
            .unwrap_or(false)
    });
    let Some(result) = firmware_report_if_current(
        &state.pool,
        generation,
        &name,
        &driver,
        access_code.as_deref(),
        fingerprint.as_deref(),
        refresh,
        public_catalogue,
    ) else {
        return Err(stale(&state.pool, generation));
    };
    if !state.pool.is_current_generation(generation) {
        return Err(stale(&state.pool, generation));
    }
    match result {
        Ok(report) => {
            let checked_at = format_modified(SystemTime::now()).unwrap_or_default();
            let public_catalogue = public_catalogue_override.unwrap_or_else(|| {
                preferences::Preferences::load()
                    .map(|settings| settings.public_firmware_catalogue)
                    .unwrap_or(false)
            });
            let entry = FirmwareUpdateEntry {
                profile: name.clone(),
                driver: kind.name().into(),
                sources: firmware_source_checks(&report, &checked_at, public_catalogue),
                report,
                checked_at,
                stale: false,
                error: None,
            };
            let changed = store_firmware_update(state, &name, generation, entry.clone());
            if changed {
                let _ = app.emit("firmware-updates-updated", &entry);
            }
            Ok(entry)
        }
        Err(error) => {
            let error = operation_error(error, Operation::FirmwareUpdateCheck);
            if let Some((entry, changed)) = retain_firmware_update_failure(state, &name, &error)
                && changed
            {
                let _ = app.emit("firmware-updates-updated", entry);
            }
            Err(error)
        }
    }
}

fn store_firmware_update(
    state: &FirmwareUpdateState,
    name: &str,
    generation: u64,
    entry: FirmwareUpdateEntry,
) -> bool {
    let Ok(mut entries) = state.entries.lock() else {
        return false;
    };
    let changed = entries
        .get(name)
        .is_none_or(|cached| cached.entry != entry || cached.generation != generation);
    entries.insert(
        name.to_owned(),
        CachedFirmwareUpdate {
            checked_at: Instant::now(),
            generation,
            entry,
        },
    );
    changed
}

fn retain_firmware_update_failure(
    state: &FirmwareUpdateState,
    name: &str,
    error: &CommandError,
) -> Option<(FirmwareUpdateEntry, bool)> {
    let mut entries = state.entries.lock().ok()?;
    let cached = entries.get_mut(name)?;
    let previous = cached.entry.clone();
    cached.entry.stale = true;
    cached.entry.error = Some(error.clone());
    Some((cached.entry.clone(), cached.entry != previous))
}

fn invalidate_firmware_updates(state: &FirmwareUpdateState, name: &str) {
    if let Ok(mut entries) = state.entries.lock() {
        entries.remove(&name.to_ascii_lowercase());
    }
}

/// Tries to read the configured authentication credential without exposing it.
/// On Secret Service based desktops this access can also cause the OS to
/// present its normal unlock prompt; Melt never attempts to unlock it
/// itself.
#[tauri::command(async)]
fn probe_keychain(name: String) -> Result<KeychainProbe, CommandError> {
    let config = Config::load().map_err(|_| unreadable_config())?;
    let profile = config
        .get_profile(&name.to_ascii_lowercase())
        .ok_or_else(|| CommandError::new("profileNotFound"))?;
    let driver = drivers::profile(profile).map_err(|_| CommandError::new("profileInvalid"))?;
    let kind = driver.driver();

    match access_code(&profile.driver, &name, kind) {
        Ok(_) => Ok(KeychainProbe {
            available: true,
            reason: None,
        }),
        Err(error) if error.code == "accessCodeUnavailable" => Ok(KeychainProbe {
            available: true,
            reason: Some("accessCodeMissing"),
        }),
        Err(error) if error.code == "keychainFailed" => Ok(KeychainProbe {
            available: false,
            reason: Some("keychainUnavailable"),
        }),
        Err(error) => Err(error),
    }
}

/// Like [`monitored_printers`], but polls (and caches) just one printer —
/// for refreshing after an action scoped to a single printer instead of
/// re-probing every configured one.
#[tauri::command(async)]
fn printer_status(
    name: String,
    state: tauri::State<'_, MonitorState>,
) -> Result<MonitorEntry, CommandError> {
    let session = network_session().ok_or_else(network_unavailable)?;
    for _ in 0..2 {
        // A suspend interrupts the first poll; do not reconnect in the background.
        if !network_session_is(session) {
            return Err(network_unavailable());
        }
        let generation = state.pool.lifecycle_generation();
        let config = Config::load().map_err(|_| unreadable_config())?;
        let profile = config
            .get_profile(&name.to_ascii_lowercase())
            .ok_or_else(|| CommandError::new("profileNotFound"))?
            .clone();
        if let Some(entry) = cached_ui_monitor_entry(&state, &name, generation) {
            return Ok(entry);
        }
        if let Some(entry) = cached_monitor_entry_at(&state, name.clone(), profile, generation) {
            return Ok(entry);
        }
    }
    Err(CommandError::new("monitorUnavailable"))
}

/// Printer selection should repaint from the last known state immediately.
/// The monitor worker remains responsible for refreshing this snapshot; a
/// live probe is only needed when no recent entry exists.
fn cached_ui_monitor_entry(
    state: &MonitorState,
    name: &str,
    generation: u64,
) -> Option<MonitorEntry> {
    if !state.pool.is_current_generation(generation) {
        return None;
    }
    let entries = state.entries.lock().ok()?;
    let cached = entries.get(&name.to_ascii_lowercase())?;
    (!cached.invalidated
        && cached.sampled_at.elapsed() <= MAX_UI_CACHE_AGE
        && state.pool.is_current_generation(generation))
    .then(|| cached.entry.clone())
}

fn collect_monitored_printers(state: &MonitorState) -> Result<Vec<MonitorEntry>, CommandError> {
    let generation = state.pool.lifecycle_generation();
    let config = Config::load().map_err(|_| unreadable_config())?;
    let profiles = config.sorted_profiles();
    let mut entries = state
        .entries
        .lock()
        .map_err(|_| CommandError::new("monitorUnavailable"))?;
    entries.retain(|name, _| profiles.iter().any(|profile| profile.name == *name));
    drop(entries);
    state
        .pool
        .retain(|name| profiles.iter().any(|profile| profile.name == name));

    // ponytail: fan out one thread per printer instead of `monitor::DEFAULT_WORKERS`-bounded
    // pool; printer counts are small (single-digit) so a cap isn't worth the complexity yet.
    let collected = thread::scope(|scope| {
        profiles
            .into_iter()
            .map(|named| {
                scope
                    .spawn(|| cached_monitor_entry_at(state, named.name, named.profile, generation))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|handle| handle.join().expect("monitor thread panicked"))
            .collect()
    });
    if !state.pool.is_current_generation(generation) {
        return Err(CommandError::new("monitorUnavailable"));
    }
    Ok(collected)
}

const STATUS_CACHE_FILE: &str = "melt-status-cache.json";
const MAX_UI_CACHE_AGE: Duration = Duration::from_secs(30);

/// Last known `monitoring-updated` payload, persisted as raw JSON so a
/// restart can repaint it immediately instead of showing nothing until the
/// first live poll completes. Values are never round-tripped back into
/// `MonitorEntry` (some of its fields borrow `&'static str`, which can't
/// implement `Deserialize`) — the cache exists only to be forwarded
/// untouched as an event payload.
fn save_status_cache(entries: &[MonitorEntry]) {
    if let Ok(dir) = config_dir() {
        save_status_cache_to(&dir, entries);
    }
}

fn save_status_cache_to(dir: &std::path::Path, entries: &[MonitorEntry]) {
    let Ok(bytes) = serde_json::to_vec(entries) else {
        return;
    };
    let _ = std::fs::create_dir_all(dir).and_then(|()| {
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.persist(dir.join(STATUS_CACHE_FILE))
            .map_err(|error| error.error)?;
        Ok(())
    });
}

fn load_status_cache() -> Option<serde_json::Value> {
    load_status_cache_from(&config_dir().ok()?)
}

fn load_status_cache_from(dir: &std::path::Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(dir.join(STATUS_CACHE_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Every successful poll stamps a new `observed_at`, which the UI needs to
/// show a reading's age but which would otherwise make each 5 s poll look
/// like a change worth writing to disk. The cache is rewritten only when
/// something else changed, or at a slow heartbeat so the ages a restart
/// repaints from it don't drift arbitrarily far behind reality.
const STATUS_CACHE_HEARTBEAT: Duration = Duration::from_secs(300);

fn without_observed_at(entries: &[MonitorEntry]) -> Vec<MonitorEntry> {
    entries
        .iter()
        .cloned()
        .map(|entry| MonitorEntry {
            observed_at: None,
            ..entry
        })
        .collect()
}

#[derive(Default)]
struct StatusCacheThrottle {
    saved: Option<(Vec<MonitorEntry>, Instant)>,
}

impl StatusCacheThrottle {
    /// Records `entries` as saved and returns true when they should be
    /// written; false when only freshness changed since the last write.
    fn should_save(&mut self, entries: &[MonitorEntry], now: Instant) -> bool {
        let comparable = without_observed_at(entries);
        if let Some((saved, saved_at)) = &self.saved
            && *saved == comparable
            && now.duration_since(*saved_at) < STATUS_CACHE_HEARTBEAT
        {
            return false;
        }
        self.saved = Some((comparable, now));
        true
    }
}

fn start_monitor_worker(app: tauri::AppHandle, state: MonitorState, presence: PresenceState) {
    thread::spawn(move || {
        let mut previous_entries: Option<Vec<MonitorEntry>> = None;
        let mut previous_session = None;
        let mut cache_throttle = StatusCacheThrottle::default();
        loop {
            // One polling loop for the app's lifetime; on Android it idles while
            // backgrounded or without local-network permission.
            let session = LIFECYCLE.wait_for_session();
            if previous_session.replace(session) != Some(session) {
                // A new session starts from stale readings, so its first
                // result must reach the interface even if it looks unchanged.
                previous_entries = None;
            }
            let cycle_started = Instant::now();
            if let Ok(entries) = collect_monitored_printers(&state)
                && LIFECYCLE.session() == Some(session)
            {
                if update_presence_from_monitor(&presence, &entries) {
                    let _ = app.emit("presence-updated", ());
                }
                if previous_entries.as_ref() != Some(&entries) {
                    use tauri::Emitter;
                    if cache_throttle.should_save(&entries, Instant::now()) {
                        save_status_cache(&entries);
                    }
                    let _ = app.emit("monitoring-updated", entries.clone());
                    emit_status_notifications(&app, &state);
                    previous_entries = Some(entries);
                }
            }
            LIFECYCLE.sleep(
                session,
                Duration::from_secs(5).saturating_sub(cycle_started.elapsed()),
            );
        }
    });
}

/// Whether Melt may use the local network: always on desktop; on Android,
/// while in the foreground with the local-network permission.
static LIFECYCLE: LazyLock<Lifecycle> = LazyLock::new(|| {
    if cfg!(mobile) {
        Lifecycle::waiting()
    } else {
        Lifecycle::always_active()
    }
});
static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// The session work is admitted in; recheck it with [`network_session_is`]
/// before a retry, queued step, or publishing a result.
pub(crate) fn network_session() -> Option<u64> {
    LIFECYCLE.session()
}

pub(crate) fn network_session_is(session: u64) -> bool {
    LIFECYCLE.is_current(session)
}

fn network_unavailable() -> CommandError {
    CommandError::new("networkUnavailable")
}

/// Android reports from `MainActivity`: foreground state and the
/// local-network permission. `None` keeps the current value.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn report_network_access(foreground: Option<bool>, permission: Option<Permission>) {
    if LIFECYCLE.update(foreground, permission) != Change::Unchanged {
        apply_network_change(false);
    }
}

/// Android reports a different default network: reconnect from scratch.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn report_network_available() {
    apply_network_change(true);
}

/// Replaces an active session after a network change, clearing the pool
/// first so nothing the new session admits is discarded by a late clear.
/// Returns the stale snapshot, or `None` without an active session.
fn restart_monitoring(lifecycle: &Lifecycle, state: &MonitorState) -> Option<Vec<MonitorEntry>> {
    lifecycle.session()?;
    let entries = suspend_monitoring(state);
    lifecycle.restart();
    Some(entries)
}

fn apply_network_change(restart: bool) {
    let Some(app) = APP.get().cloned() else {
        return;
    };
    // Releasing sessions waits for admitted printer calls, which can block on
    // a network timeout; keep that off the Android main thread.
    thread::spawn(move || {
        // One change at a time, so the last `network-access` emitted carries
        // the newest state even when Android reports changes in quick bursts.
        static APPLYING: Mutex<()> = Mutex::new(());
        let _applying = APPLYING.lock().unwrap_or_else(|error| error.into_inner());
        let state = app.state::<MonitorState>();
        let entries = if restart {
            restart_monitoring(&LIFECYCLE, &state).unwrap_or_default()
        } else if LIFECYCLE.session().is_none() {
            // ponytail: a resume landing between this check and the clear
            // loses its first poll; the next one comes within 5 s.
            // Release every camera viewer, and with it the camera connection;
            // the interface starts them again once access returns.
            app.state::<CameraViewers>().stop(None);
            suspend_monitoring(&state)
        } else {
            // Resumed: the stop already cleared the pool, and clearing now
            // would discard the new session's first poll.
            Vec::new()
        };
        if !entries.is_empty() {
            let _ = app.emit("monitoring-updated", entries);
        }
        let _ = app.emit("network-access", LIFECYCLE.access());
    });
}

#[tauri::command]
fn network_access() -> Access {
    LIFECYCLE.access()
}

/// Asks Android for the local-network permission again, or opens Melt's
/// system settings when Android will no longer show the prompt.
#[tauri::command]
fn request_network_access() {
    #[cfg(target_os = "android")]
    crate::android::request_local_network();
}

/// Whether system notifications may be shown: `granted`, `denied`, or
/// `prompt`. Desktop needs no permission.
#[tauri::command]
fn notification_access(app: tauri::AppHandle) -> &'static str {
    permission_name(app.notification().permission_state().ok())
}

/// Shows Android's notification prompt, or Melt's notification settings once
/// Android no longer shows the prompt after a refusal.
#[tauri::command(async)]
fn request_notification_access(app: tauri::AppHandle) -> &'static str {
    if notification_access(app.clone()) == "denied" {
        #[cfg(target_os = "android")]
        crate::android::open_notification_settings();
        return "denied";
    }
    permission_name(app.notification().request_permission().ok())
}

fn permission_name(state: Option<tauri::plugin::PermissionState>) -> &'static str {
    use tauri::plugin::PermissionState;
    match state {
        Some(PermissionState::Granted) => "granted",
        Some(PermissionState::Denied) => "denied",
        _ => "prompt",
    }
}

/// Posts a system notification. On Android only with permission, which may
/// be withdrawn at any time; in-app alerts are emitted regardless.
fn show_system_notification(app: &tauri::AppHandle, title: String, body: &str) {
    if notification_access(app.clone()) == "granted" {
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

/// Android Back with nothing left to close in the interface.
#[tauri::command]
fn leave_app() {
    #[cfg(target_os = "android")]
    crate::android::leave_app();
}

/// Commands that never touch the network, so they keep working while Android
/// blocks it. Everything else is refused then: deny by default.
const OFFLINE_COMMANDS: &[&str] = &[
    "app_info",
    "get_preferences",
    "update_notification_preferences",
    "update_firmware_catalogue_preferences",
    "configured_printers",
    "registered_drivers",
    "cached_monitoring",
    "cached_firmware_updates",
    "probe_keychain",
    "remove_configured_printer",
    "library_files",
    "library_delete_file",
    "library_add_file",
    "library_file_preview",
    "set_library_path",
    "inspect_library_print",
    "cancel_file_transfer",
    "camera_viewer_stop",
    "camera_list",
    "camera_remove",
    "camera_link",
    "camera_unlink",
    "camera_select",
    "plug_list",
    "plug_remove",
    "plug_link",
    "plug_unlink",
    "plug_observations",
    "network_access",
    "request_network_access",
    "leave_app",
    "notification_access",
    "request_notification_access",
];

/// Commands qualified on Android: deny by default, so a new desktop command
/// stays unreachable there until it is tested on the tablet. Phase 3 covers
/// profiles, status, and printer controls; files wait for phase 4, discovery
/// and cameras for phase 5, and slicers are desktop-only. `features` derives
/// what the interface shows from this list.
const MOBILE_COMMANDS: &[&str] = &[
    "app_info",
    "get_preferences",
    "update_notification_preferences",
    "configured_printers",
    "registered_drivers",
    "printer_capabilities",
    "monitored_printers",
    "cached_monitoring",
    "probe_keychain",
    "printer_status",
    "create_configured_printer",
    "update_configured_printer",
    "remove_configured_printer",
    "preview_printer_tls",
    "refresh_printer_tls",
    "printer_job_action",
    "printer_temperature_set",
    "printer_fan_set",
    "printer_motion_home",
    "printer_motion_jog",
    "printer_light_set",
    "printer_ams_drying_set",
    "printer_speed_set",
    "printer_device_action",
    "printer_emergency_stop",
    "camera_list",
    "camera_add",
    "camera_edit",
    "camera_remove",
    "camera_link",
    "camera_unlink",
    "camera_select",
    "camera_snapshot",
    "camera_mjpeg_stream",
    "camera_h264_stream",
    "camera_webrtc_offer",
    "camera_viewer_stop",
    "discover_printers",
    "cached_firmware_updates",
    "printer_firmware_updates",
    "printer_public_firmware_catalogue",
    "update_firmware_catalogue_preferences",
    "plug_list",
    "plug_add",
    "plug_edit",
    "plug_remove",
    "plug_link",
    "plug_unlink",
    "plug_status",
    "plug_set_power",
    "plug_observations",
    "printer_files",
    "printer_file_download",
    "printer_file_upload",
    "printer_file_delete",
    "printer_file_preview",
    "inspect_printer_print",
    "cancel_file_transfer",
    "library_files",
    "library_add_file",
    "library_delete_file",
    "library_file_preview",
    "set_library_path",
    "inspect_library_print",
    "print_library_file",
    "diagnostics_report",
    "network_access",
    "request_network_access",
    "leave_app",
    "notification_access",
    "request_notification_access",
];

fn allowed_now(command: &str, access: Access, mobile: bool) -> bool {
    (!mobile || MOBILE_COMMANDS.contains(&command))
        && (access.active || OFFLINE_COMMANDS.contains(&command))
}

fn start_firmware_update_worker(app: tauri::AppHandle, state: FirmwareUpdateState) {
    thread::spawn(move || {
        // Let the status monitor establish the shared sessions before doing
        // slower, non-essential update checks.
        thread::sleep(Duration::from_secs(10));
        loop {
            // On Android, a check that falls due in the background waits for
            // Melt to be on screen with local-network access again.
            let session = LIFECYCLE.wait_for_session();
            let cycle_started = Instant::now();
            if let Ok(config) = Config::load() {
                let profiles = config.sorted_profiles();
                for batch in profiles.chunks(usize::from(monitor::DEFAULT_WORKERS)) {
                    // Suspended mid-cycle: the rest waits for the next session.
                    if !LIFECYCLE.is_current(session) {
                        break;
                    }
                    thread::scope(|scope| {
                        for named in batch.iter().cloned() {
                            let app = &app;
                            let state = &state;
                            scope.spawn(move || {
                                let _ = check_firmware_updates(
                                    state,
                                    app,
                                    named.name,
                                    named.profile,
                                    false,
                                    None,
                                );
                            });
                        }
                    });
                }
            }
            thread::sleep(FIRMWARE_UPDATE_CACHE_TTL.saturating_sub(cycle_started.elapsed()));
        }
    });
}

fn update_presence_from_monitor(state: &PresenceState, entries: &[MonitorEntry]) -> bool {
    let configured = Config::load()
        .ok()
        .map(|config| {
            config
                .sorted_profiles()
                .into_iter()
                .filter(|profile| profile.profile.driver == "bambu-lan")
                .map(|profile| {
                    (
                        profile.name.to_ascii_lowercase(),
                        (
                            profile.profile.serial,
                            profile.profile.host,
                            profile.profile.model,
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    let now_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX.into()) as u64;
    let Ok(mut cache) = state.cache.lock() else {
        return false;
    };
    let mut changed = false;
    for entry in entries
        .iter()
        .filter(|entry| entry.error.is_none() && !entry.stale)
    {
        let Some((serial, configured_host, model)) =
            configured.get(&entry.name.to_ascii_lowercase())
        else {
            continue;
        };
        let Some(status) = &entry.status else {
            continue;
        };
        let Some(reported_host) = status
            .extensions
            .bambu_lan
            .as_ref()
            .and_then(|extension| extension.reported_ip.as_deref())
        else {
            continue;
        };
        let before = cache.get(serial).map(presence_identity);
        let after = cache
            .observe_status_address(
                serial,
                reported_host,
                Some(configured_host),
                model,
                status.firmware_version.as_deref(),
                now_unix_ms,
            )
            .map(presence_identity);
        changed |= before != after;
    }
    changed
}

fn presence_identity(
    presence: &melt_core::bambu::PrinterPresence,
) -> (String, Option<String>, String, Option<String>) {
    (
        presence.host.clone(),
        presence.suggested_host.clone(),
        presence.model.clone(),
        presence.firmware.clone(),
    )
}

fn start_presence_worker(app: tauri::AppHandle, state: PresenceState) {
    const SCAN_WINDOW: Duration = Duration::from_secs(4);
    const CYCLE: Duration = Duration::from_secs(15);
    const RETENTION: Duration = Duration::from_secs(60);
    thread::spawn(move || {
        loop {
            // On Android, scan only while Melt has local-network access.
            let session = LIFECYCLE.wait_for_session();
            let cycle_started = Instant::now();
            let discovered = state.scan_lock.lock().ok().and_then(|_scan| {
                LIFECYCLE
                    .is_current(session)
                    .then(|| melt_core::bambu::discover(SCAN_WINDOW).ok())
                    .flatten()
            });
            if let Some(discovered) = discovered.filter(|_| LIFECYCLE.is_current(session)) {
                update_presence_cache(&state, &discovered, RETENTION);
                let _ = app.emit("presence-updated", ());
            }
            LIFECYCLE.sleep(session, CYCLE.saturating_sub(cycle_started.elapsed()));
        }
    });
}

fn update_presence_cache(
    state: &PresenceState,
    discovered: &[melt_core::bambu::DiscoveredPrinter],
    retention: Duration,
) {
    let configured = Config::load()
        .ok()
        .map(|config| {
            config
                .sorted_profiles()
                .into_iter()
                .filter(|profile| profile.profile.driver == "bambu-lan")
                .filter(|profile| !profile.profile.serial.trim().is_empty())
                .map(|profile| {
                    (
                        profile.profile.serial.trim().to_ascii_uppercase(),
                        profile.profile.host,
                    )
                })
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    let now_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX.into()) as u64;
    if let Ok(mut cache) = state.cache.lock() {
        for printer in discovered {
            let host = configured
                .get(&printer.serial.trim().to_ascii_uppercase())
                .map(String::as_str);
            cache.observe(printer, host, now_unix_ms);
        }
        cache.retain_seen_since(now_unix_ms.saturating_sub(retention.as_millis() as u64));
    }
}

/// What a status change is worth announcing. Completion needs a job that ran
/// to its end: a cancelled job lands in `Idle` as well and announces nothing.
fn notification_kind(
    preferences: &NotificationPreferences,
    old: &MonitorEntry,
    new: &MonitorEntry,
) -> Option<&'static str> {
    let old_state = old.status.as_ref().map(|status| status.state);
    let new_state = new.status.as_ref().map(|status| status.state);
    if preferences.completion
        && matches!(
            old_state,
            Some(moonraker::PrinterState::Printing | moonraker::PrinterState::Paused)
        )
        && new_state == Some(moonraker::PrinterState::Idle)
        && new
            .status
            .as_ref()
            .is_some_and(|status| status.job_completed)
    {
        Some("completion")
    } else if preferences.failure
        && new_state == Some(moonraker::PrinterState::Error)
        && old_state != new_state
    {
        Some("failure")
    } else if preferences.disconnection && old.error.is_none() && new.error.is_some() {
        Some("disconnection")
    } else {
        None
    }
}

fn drying_finished(before: &moonraker::AmsDrying, after: &moonraker::AmsDrying) -> bool {
    use moonraker::DryingStatus::{Cooling, Drying, Off};
    // A zero timer can also be a transient reading, a stop or a power loss.
    // Require a witnessed end of the countdown or cooling, then explicit Off.
    (before.status == Cooling || (before.status == Drying && before.minutes_remaining == Some(1)))
        && after.status == Off
        && after.minutes_remaining.is_none()
}

fn completed_dryers(old: &MonitorEntry, new: &MonitorEntry) -> Vec<u32> {
    fn units(entry: &MonitorEntry) -> Option<&[moonraker::AmsUnit]> {
        if entry.stale
            || entry.error.is_some()
            || !matches!(entry.connection_state, MonitorConnectionState::Live)
        {
            return None;
        }
        Some(
            &entry
                .status
                .as_ref()?
                .extensions
                .bambu_lan
                .as_ref()?
                .ams
                .as_ref()?
                .units,
        )
    }
    let (Some(previous), Some(current)) = (units(old), units(new)) else {
        return Vec::new();
    };
    current
        .iter()
        .filter_map(|unit| {
            let prior = previous
                .iter()
                .find(|other| other.id == unit.id && other.kind == unit.kind)?;
            drying_finished(prior.drying.as_ref()?, unit.drying.as_ref()?).then_some(unit.id)
        })
        .collect()
}

fn emit_status_notifications(app: &tauri::AppHandle, state: &MonitorState) {
    let current = state
        .entries
        .lock()
        .ok()
        .map(|entries| {
            entries
                .iter()
                .map(|(name, cached)| (name.clone(), cached.entry.clone()))
                .collect::<HashMap<_, _>>()
        })
        .unwrap_or_default();
    let preferences = preferences::Preferences::load()
        .ok()
        .map(|value| value.notifications)
        .unwrap_or_default();
    let mut previous = match state.previous.lock() {
        Ok(previous) => previous,
        Err(_) => return,
    };
    for (name, entry) in &current {
        let Some(old) = previous.get(name) else {
            continue;
        };
        if preferences.drying_completion {
            for id in completed_dryers(old, entry) {
                let title = format!("{name} · AMS {id}");
                let _ = app.emit(
                    "printer-notification",
                    NotificationEvent {
                        kind: "dryingCompletion",
                        printer: title.clone(),
                    },
                );
                show_system_notification(app, title, "Filament drying finished.");
            }
        }
        if let Some(kind) = notification_kind(&preferences, old, entry) {
            let _ = app.emit(
                "printer-notification",
                NotificationEvent {
                    kind,
                    printer: name.clone(),
                },
            );
            let body = match kind {
                "completion" => "Print finished.",
                "failure" => "Print failed or was aborted.",
                _ => "Connection lost.",
            };
            show_system_notification(app, name.clone(), body);
        }
    }
    *previous = current;
}

fn cached_monitor_entry_at(
    state: &MonitorState,
    name: String,
    profile: Profile,
    generation: u64,
) -> Option<MonitorEntry> {
    if !state.pool.is_current_generation(generation) {
        return None;
    }
    let now = Instant::now();
    if let Ok(entries) = state.entries.lock()
        && let Some(cached) = entries
            .get(&name)
            .filter(|cached| cached.next_poll > now && !cached.invalidated)
    {
        return state
            .pool
            .is_current_generation(generation)
            .then(|| cached.entry.clone());
    }

    if let Ok(mut entries) = state.entries.lock() {
        entries
            .entry(name.clone())
            .or_insert_with(|| CachedMonitor {
                next_poll: now,
                sampled_at: now,
                started_at: now,
                observed_at: None,
                backoff: monitor::Backoff::new(monitor::DEFAULT_INTERVAL),
                invalidated: false,
                entry: MonitorEntry {
                    name: name.clone(),
                    driver: profile.driver.clone(),
                    status: None,
                    error: None,
                    stale: true,
                    connection_state: MonitorConnectionState::Connecting,
                    observed_at: None,
                },
            });
    }

    let Some(mut entry) = monitor_printer(&state.pool, name.clone(), profile, generation) else {
        if let Ok(mut entries) = state.entries.lock() {
            entries.remove(&name);
        }
        return None;
    };
    if !state.pool.is_current_generation(generation) {
        return None;
    }
    if let Ok(mut entries) = state.entries.lock() {
        if !state.pool.is_current_generation(generation) {
            return None;
        }
        let previous = entries.get(&name);
        if entry.status.is_none()
            && let Some(previous) = previous
            && let Some(status) = previous.entry.status.clone()
        {
            entry.status = Some(status);
            entry.observed_at = previous.entry.observed_at.clone();
            entry.stale = true;
        }
        let started_at = previous.map_or(now, |cached| cached.started_at);
        let observed_at = if entry.error.is_none() {
            Some(now)
        } else {
            previous.and_then(|cached| cached.observed_at)
        };
        entry.connection_state =
            monitor_connection_state(now, started_at, observed_at, entry.error.is_some());
        let cached = entries.entry(name).or_insert_with(|| CachedMonitor {
            next_poll: now,
            sampled_at: now,
            started_at,
            observed_at,
            backoff: monitor::Backoff::new(monitor::DEFAULT_INTERVAL),
            invalidated: false,
            entry: entry.clone(),
        });
        let delay = cached.backoff.after_result(entry.error.is_none());
        cached.next_poll = now + delay;
        cached.sampled_at = Instant::now();
        cached.observed_at = observed_at;
        cached.invalidated = false;
        cached.entry = entry.clone();
    }
    Some(entry)
}

fn monitor_connection_state(
    now: Instant,
    started_at: Instant,
    observed_at: Option<Instant>,
    failed: bool,
) -> MonitorConnectionState {
    if !failed {
        return MonitorConnectionState::Live;
    }
    match observed_at {
        Some(observed) if now.saturating_duration_since(observed) < MONITOR_OFFLINE_AFTER => {
            MonitorConnectionState::Recovering
        }
        Some(_) => MonitorConnectionState::Offline,
        None if now.saturating_duration_since(started_at) < MONITOR_OFFLINE_AFTER => {
            MonitorConnectionState::Synchronizing
        }
        None => MonitorConnectionState::Offline,
    }
}

fn monitor_printer(
    pool: &ConnectionPool,
    name: String,
    profile: Profile,
    generation: u64,
) -> Option<MonitorEntry> {
    let driver = profile.driver.clone();
    let driver_profile = match drivers::profile(&profile) {
        Ok(profile) => profile,
        Err(_) => {
            return Some(MonitorEntry {
                name,
                driver,
                status: None,
                error: Some(CommandError::new("profileInvalid")),
                stale: true,
                connection_state: MonitorConnectionState::Offline,
                observed_at: None,
            });
        }
    };
    let kind = driver_profile.driver();
    if !kind.supports(Operation::Status) {
        return Some(MonitorEntry {
            name,
            driver,
            status: None,
            error: Some(CommandError::of("driverUnsupported", Operation::Status)),
            stale: true,
            connection_state: MonitorConnectionState::Offline,
            observed_at: None,
        });
    }
    let access_code = match access_code(&profile.driver, &name, kind) {
        Ok(access_code) => access_code,
        Err(error) => {
            return Some(MonitorEntry {
                name,
                driver,
                status: None,
                error: Some(error),
                stale: true,
                connection_state: MonitorConnectionState::Offline,
                observed_at: None,
            });
        }
    };
    let tls_fingerprint = match tls_fingerprint(&profile.driver, &name, kind, profile.insecure) {
        Ok(fingerprint) => fingerprint,
        Err(error) => {
            return Some(MonitorEntry {
                name,
                driver,
                status: None,
                error: Some(error),
                stale: true,
                connection_state: MonitorConnectionState::Offline,
                observed_at: None,
            });
        }
    };
    let status = pool.status_if_current(
        generation,
        &name,
        &driver_profile,
        access_code.as_deref(),
        tls_fingerprint.as_deref(),
    )?;
    Some(match status {
        Ok(status) => MonitorEntry {
            name,
            driver,
            status: Some(status),
            error: None,
            stale: false,
            connection_state: MonitorConnectionState::Live,
            observed_at: time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .ok(),
        },
        Err(error) => MonitorEntry {
            name,
            driver,
            status: None,
            error: Some(operation_error(error, Operation::Status)),
            stale: true,
            connection_state: MonitorConnectionState::Synchronizing,
            observed_at: None,
        },
    })
}

#[tauri::command(async)]
fn create_configured_printer(
    request: profiles::CreateRequest,
) -> Result<profiles::CreateResult, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    profiles::create(dir, &SystemKeychain, request).map_err(create_error)
}

#[tauri::command(async)]
fn update_configured_printer(
    name: String,
    request: profiles::CreateRequest,
    state: tauri::State<'_, MonitorState>,
    firmware_state: tauri::State<'_, FirmwareUpdateState>,
) -> Result<profiles::UpdateResult, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    let result = profiles::update(dir, &SystemKeychain, &name, request).map_err(create_error)?;
    state.pool.remove(&name);
    invalidate(&state, &name);
    invalidate_firmware_updates(&firmware_state, &name);
    if result.name != name {
        state.pool.remove(&result.name);
        invalidate(&state, &result.name);
        invalidate_firmware_updates(&firmware_state, &result.name);
    }
    Ok(result)
}

fn create_error(error: profiles::ProfileError) -> CommandError {
    CommandError::new(match error {
        profiles::ProfileError::MissingName => "profileMissingName",
        profiles::ProfileError::InvalidName => "profileInvalidName",
        profiles::ProfileError::InvalidHost => "profileInvalidHost",
        profiles::ProfileError::InvalidAccessCode => "profileInvalidAccessCode",
        profiles::ProfileError::InvalidTlsFingerprint => "profileInvalidFingerprint",
        profiles::ProfileError::MissingAccessCode => "profileMissingAccessCode",
        profiles::ProfileError::Config(ConfigError::ProfileAlreadyExists) => "profileExists",
        profiles::ProfileError::Driver(error) => {
            return operation_error(error, Operation::Verify);
        }
        profiles::ProfileError::Secret(_) | profiles::ProfileError::RollbackFailed => {
            "keychainFailed"
        }
        profiles::ProfileError::Config(_) => "configUnwritable",
        profiles::ProfileError::NotFound(_) => "profileNotFound",
    })
}

#[tauri::command(async)]
fn refresh_printer_tls(
    request: TlsRefreshRequest,
    state: tauri::State<'_, MonitorState>,
    firmware_state: tauri::State<'_, FirmwareUpdateState>,
) -> Result<profiles::TlsRefreshResult, CommandError> {
    if !request.confirmed {
        return Err(CommandError::new("tlsUnconfirmed"));
    }
    let dir = config_dir().map_err(|_| unreadable_config())?;
    let result =
        profiles::store_tls_fingerprint(dir, &SystemKeychain, &request.name, &request.fingerprint)
            .map_err(create_error)?;
    state.pool.remove(&request.name);
    invalidate(&state, &request.name);
    invalidate_firmware_updates(&firmware_state, &request.name);
    Ok(result)
}

#[tauri::command(async)]
fn preview_printer_tls(name: String) -> Result<String, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    profiles::preview_tls(dir, &name, None).map_err(create_error)
}

#[tauri::command(async)]
fn printer_files(request: FileListRequest) -> Result<moonraker::FileList, CommandError> {
    let printer = desktop_printer(&request.name, Operation::FileList)?;
    let mut files = drivers::file_list(
        &printer.driver,
        printer.access_code.as_deref(),
        printer.tls_fingerprint.as_deref(),
        &request.path,
        false,
    )
    .map_err(|error| operation_error(error, Operation::FileList))?;
    let search = request.search.trim().to_ascii_lowercase();
    if !search.is_empty() {
        files
            .entries
            .retain(|entry| entry.name.to_ascii_lowercase().contains(&search));
    }
    files.entries.sort_by(|left, right| {
        let left_rank = (left.entry_type != moonraker::FileEntryType::Directory) as u8;
        let right_rank = (right.entry_type != moonraker::FileEntryType::Directory) as u8;
        left_rank
            .cmp(&right_rank)
            .then_with(|| {
                left.name
                    .to_ascii_lowercase()
                    .cmp(&right.name.to_ascii_lowercase())
            })
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(files)
}

#[tauri::command(async)]
fn library_files(
    request: LibraryListRequest,
    app: tauri::AppHandle,
) -> Result<LibraryListResponse, CommandError> {
    let absolute = if request.path.trim().is_empty() {
        default_library_dir(&app)?
    } else {
        library_path(&app, &request.path)?
    };
    let read_dir =
        std::fs::read_dir(&absolute).map_err(|_| CommandError::new("libraryUnavailable"))?;
    let mut entries = Vec::new();
    for entry in read_dir {
        let Ok(entry) = entry else { continue };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let entry_type = if metadata.is_dir() {
            moonraker::FileEntryType::Directory
        } else {
            moonraker::FileEntryType::File
        };
        let path = entry.path().to_string_lossy().into_owned();
        let media_type = moonraker::infer_file_media_type(&path);
        entries.push(moonraker::FileEntry {
            name,
            root: "library",
            device_path: path.clone(),
            path,
            entry_type,
            media_type,
            size_bytes: (!metadata.is_dir()).then_some(metadata.len() as i64),
            modified_at: metadata.modified().ok().and_then(format_modified),
            metadata: BTreeMap::new(),
        });
    }
    entries.sort_by(|left, right| {
        let left_rank = (left.entry_type != moonraker::FileEntryType::Directory) as u8;
        let right_rank = (right.entry_type != moonraker::FileEntryType::Directory) as u8;
        left_rank.cmp(&right_rank).then_with(|| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
        })
    });
    watch_library_dir(&app, &absolute);
    let library_dir = if cfg!(mobile) {
        mobile_library_root(&app)?
    } else {
        default_library_dir(&app)?
    };
    Ok(LibraryListResponse {
        // Android cannot navigate above its library.
        parent: absolute
            .parent()
            .filter(|_| !cfg!(mobile) || absolute != library_dir)
            .map(|parent| parent.to_string_lossy().into_owned()),
        breadcrumbs: library_breadcrumbs(&absolute, &library_dir),
        path: absolute.to_string_lossy().into_owned(),
        entries,
    })
}

#[tauri::command(async)]
fn library_delete_file(
    request: LibraryDeleteRequest,
    app: tauri::AppHandle,
) -> Result<(), CommandError> {
    let absolute = library_path(&app, &request.path)?;
    std::fs::remove_file(&absolute).map_err(|_| CommandError::new("libraryUnavailable"))
}

#[tauri::command(async)]
fn library_add_file(
    request: LibraryAddRequest,
    app: tauri::AppHandle,
) -> Result<LibraryListResponse, CommandError> {
    let directory = library_path(&app, &request.directory)?;
    #[cfg(target_os = "android")]
    import_document(&app, &directory, &request.source)?;
    #[cfg(not(target_os = "android"))]
    {
        let source = std::path::Path::new(&request.source);
        let filename = source
            .file_name()
            .ok_or_else(|| CommandError::new("libraryPathInvalid"))?;
        let destination = directory.join(filename);
        std::fs::copy(source, &destination).map_err(|_| CommandError::new("libraryUnavailable"))?;
    }
    library_files(
        LibraryListRequest {
            path: directory.to_string_lossy().into_owned(),
        },
        app,
    )
}

/// Copies a picked document into `directory` under its provider name, which
/// must be a plain file name, numbered rather than replacing an existing file.
#[cfg(target_os = "android")]
fn import_document(
    app: &tauri::AppHandle,
    directory: &std::path::Path,
    uri: &str,
) -> Result<(), CommandError> {
    let staged = tempfile::NamedTempFile::new_in(mobile_staging_dir(app)?)
        .map_err(|_| CommandError::new("libraryUnavailable"))?;
    let name = crate::android::import_document(uri, staged.path())
        .map_err(|_| CommandError::new("libraryUnavailable"))?;
    let name = crate::library::file_name(&name)
        .ok_or_else(|| CommandError::new("libraryPathInvalid"))?
        .to_owned();
    staged
        .as_file()
        .sync_all()
        .map_err(|_| CommandError::new("libraryUnavailable"))?;
    let mut staged = staged;
    loop {
        match staged.persist_noclobber(crate::library::free_name(directory, &name)) {
            Ok(_) => return Ok(()),
            // Another import took the name in between; try the next number.
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                staged = error.file;
            }
            Err(_) => return Err(CommandError::new("libraryUnavailable")),
        }
    }
}

/// Persists the folder the file library last browsed, so it reopens there
/// on the next launch instead of always resetting to the default location.
#[tauri::command(async)]
fn set_library_path(
    path: String,
    state: tauri::State<'_, PreferencesState>,
    app: tauri::AppHandle,
) -> Result<(), CommandError> {
    let absolute = library_path(&app, &path)?;
    if !absolute.is_dir() {
        return Err(CommandError::new("libraryPathInvalid"));
    }
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| CommandError::new("preferencesUnwritable"))?;
    let dir = preferences::preferences_dir().map_err(preferences_error)?;
    let mut stored = preferences::Preferences::open(&dir).map_err(preferences_error)?;
    stored.library_path = Some(absolute.to_string_lossy().into_owned());
    stored.save(&dir).map_err(preferences_error)
}

#[tauri::command(async)]
fn inspect_library_print(
    request: LibraryInspectRequest,
    app: tauri::AppHandle,
) -> Result<melt_core::bambu::PrintPackage, CommandError> {
    let absolute = library_path(&app, &request.path)?;
    melt_core::bambu::inspect_print_package(&absolute)
        .map_err(|_| CommandError::new("jobFileInvalid"))
}

#[tauri::command(async)]
fn inspect_printer_print(
    request: PrinterFileRequest,
) -> Result<melt_core::bambu::PrintPackage, CommandError> {
    let printer = desktop_printer(&request.name, Operation::FileDownload)?;
    let mut temporary =
        tempfile::NamedTempFile::new().map_err(|_| CommandError::new("jobFileInvalid"))?;
    drivers::download_to(
        &printer.driver,
        printer.access_code.as_deref(),
        printer.tls_fingerprint.as_deref(),
        &request.device_path,
        temporary.as_file_mut(),
    )
    .map_err(|error| operation_error(error, Operation::FileDownload))?;
    let mut package = melt_core::bambu::inspect_print_package(temporary.path())
        .map_err(|_| CommandError::new("jobFileInvalid"))?;
    package.source_file_name = request
        .device_path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    package.source = request.device_path.into();
    Ok(package)
}

#[tauri::command(async)]
fn print_library_file(
    request: LibraryPrintRequest,
    state: tauri::State<'_, MonitorState>,
    app: tauri::AppHandle,
) -> Result<moonraker::JobResult, CommandError> {
    let absolute = library_path(&app, &request.path)?;
    let source_filename = absolute
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CommandError::new("libraryPathInvalid"))?;
    let (generation, printer) =
        pooled_desktop_printer(&state, &request.printer, Operation::FileUpload)?;
    let mut options = melt_core::bambu::JobStartOptions::default();
    let device_path = if printer.driver.driver() == drivers::Driver::BambuLan
        && source_filename.to_ascii_lowercase().ends_with(".3mf")
    {
        let inventory = state
            .entries
            .lock()
            .ok()
            .and_then(|entries| entries.get(&request.printer)?.entry.status.clone())
            .and_then(|status| status.extensions.bambu_lan)
            .and_then(|extension| extension.ams);
        let preflight = melt_core::bambu::preflight_print_package(
            &absolute,
            request.display_name.as_deref(),
            request.plate,
            inventory.as_ref(),
        )
        .map_err(|_| CommandError::new("jobFileInvalid"))?;
        if !preflight.ready {
            return Err(CommandError::new("jobFileInvalid"));
        }
        options.plate = Some(preflight.selected_plate.index);
        options.display_name = Some(preflight.names.display_name.clone());
        if let Some(mapping) = &preflight.filament_mapping
            && mapping.status == melt_core::bambu::MappingStatus::Exact
        {
            options.use_ams = mapping.use_ams;
            options.ams_mapping.clone_from(&mapping.ams_mapping);
            options.ams_mapping2.clone_from(&mapping.ams_mapping2);
            options.nozzle_mapping.clone_from(&mapping.nozzle_mapping);
        }
        let _ = app.emit(
            "print-stage",
            melt_core::bambu::PrintStageEvent {
                stage: melt_core::bambu::PrintStage::Inspect,
                percent: Some(10),
                bytes_transferred: None,
                detail: Some(preflight.names.display_name),
            },
        );
        format!("/{}", preflight.names.remote_filename)
    } else {
        format!("/{source_filename}")
    };
    let _ = app.emit(
        "print-stage",
        melt_core::bambu::PrintStageEvent {
            stage: melt_core::bambu::PrintStage::Upload,
            percent: Some(30),
            bytes_transferred: Some(0),
            detail: Some(device_path.clone()),
        },
    );
    upload_print_file(
        &state,
        generation,
        &printer,
        &absolute,
        &device_path,
        request.overwrite,
    )?;
    let _ = app.emit(
        "print-stage",
        melt_core::bambu::PrintStageEvent {
            stage: melt_core::bambu::PrintStage::SendCommand,
            percent: Some(80),
            bytes_transferred: None,
            detail: None,
        },
    );
    ensure_state(
        &state,
        generation,
        &printer,
        &READY_FOR_WORK,
        Operation::JobStart,
    )?;
    let result = current_pool_operation(&state, generation, Operation::JobStart, |pool| {
        pool.job_start(
            &request.printer,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            &device_path,
            options,
        )
    });
    invalidate(&state, &request.printer);
    if result.is_ok() {
        let _ = app.emit(
            "print-stage",
            melt_core::bambu::PrintStageEvent {
                stage: melt_core::bambu::PrintStage::Finished,
                percent: Some(100),
                bytes_transferred: None,
                detail: None,
            },
        );
    }
    result
}

/// Uploads a print file only to a printer ready for work, so a refused print
/// never replaces a file on it, and replaces a file of the same name only
/// when the user confirmed it. Starting the job checks readiness again.
fn upload_print_file(
    state: &MonitorState,
    generation: u64,
    printer: &DesktopPrinter,
    source: &std::path::Path,
    device_path: &str,
    overwrite: bool,
) -> Result<(), CommandError> {
    ensure_state(
        state,
        generation,
        printer,
        &READY_FOR_WORK,
        Operation::JobStart,
    )?;
    drivers::upload_file(
        &printer.driver,
        printer.access_code.as_deref(),
        printer.tls_fingerprint.as_deref(),
        source,
        device_path,
        overwrite,
    )
    .map(|_| ())
    .map_err(|error| operation_error(error, Operation::FileUpload))
}

#[tauri::command(async)]
fn printer_job_action(
    request: JobActionRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::JobResult, CommandError> {
    if !request.confirmed {
        return Err(CommandError::new("actionUnconfirmed"));
    }
    let operation = match request.action.as_str() {
        "start" => Operation::JobStart,
        "pause" => Operation::JobPause,
        "resume" => Operation::JobResume,
        "cancel" => Operation::JobCancel,
        _ => return Err(CommandError::new("actionUnsupported")),
    };
    let (generation, printer) = pooled_desktop_printer(&state, &request.name, operation)?;
    let allowed = match request.action.as_str() {
        "start" => &READY_FOR_WORK[..],
        "pause" => &[moonraker::PrinterState::Printing][..],
        "resume" => &[moonraker::PrinterState::Paused][..],
        "cancel" => &[
            moonraker::PrinterState::Printing,
            moonraker::PrinterState::Paused,
        ][..],
        _ => unreachable!("action is validated above"),
    };
    ensure_state(&state, generation, &printer, allowed, operation)?;
    let device_path = if request.action == "start" {
        Some(
            request
                .device_path
                .as_deref()
                .filter(|path| !path.is_empty())
                .ok_or_else(|| CommandError::new("jobFileMissing"))?,
        )
    } else {
        None
    };
    let result = current_pool_operation(&state, generation, operation, |pool| {
        match request.action.as_str() {
            "start" => pool.job_start(
                &request.name,
                &printer.driver,
                printer.access_code.as_deref(),
                printer.tls_fingerprint.as_deref(),
                device_path.expect("start device path was validated"),
                request.options.clone(),
            ),
            "pause" => pool.job_pause(
                &request.name,
                &printer.driver,
                printer.access_code.as_deref(),
                printer.tls_fingerprint.as_deref(),
            ),
            "resume" => pool.job_resume(
                &request.name,
                &printer.driver,
                printer.access_code.as_deref(),
                printer.tls_fingerprint.as_deref(),
            ),
            "cancel" => pool.job_cancel(
                &request.name,
                &printer.driver,
                printer.access_code.as_deref(),
                printer.tls_fingerprint.as_deref(),
            ),
            _ => unreachable!("action is validated above"),
        }
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_temperature_set(
    request: TemperatureRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::TemperatureResult, CommandError> {
    if let (Some(temperature), Some(target_celsius)) =
        (request.temperature.as_deref(), request.target_celsius)
    {
        let (generation, printer) =
            pooled_desktop_printer(&state, &request.name, Operation::TemperatureSet)?;
        ensure_state(
            &state,
            generation,
            &printer,
            &READY_FOR_WORK,
            Operation::TemperatureSet,
        )?;
        let result =
            current_pool_operation(&state, generation, Operation::TemperatureSet, |pool| {
                pool.temperature_set_item(
                    &request.name,
                    &printer.driver,
                    printer.access_code.as_deref(),
                    printer.tls_fingerprint.as_deref(),
                    temperature,
                    target_celsius,
                )
            });
        invalidate(&state, &request.name);
        return result;
    }
    if request.temperature.is_some() || request.target_celsius.is_some() {
        return Err(CommandError::new("temperatureTargetMissing"));
    }
    let targets = moonraker::TemperatureTargets {
        nozzle_celsius: request.nozzle_celsius,
        bed_celsius: request.bed_celsius,
        chamber_celsius: request.chamber_celsius,
    };
    if targets.nozzle_celsius.is_none()
        && targets.bed_celsius.is_none()
        && targets.chamber_celsius.is_none()
    {
        return Err(CommandError::new("temperatureTargetMissing"));
    }
    let (generation, printer) =
        pooled_desktop_printer(&state, &request.name, Operation::TemperatureSet)?;
    ensure_state(
        &state,
        generation,
        &printer,
        &READY_FOR_WORK,
        Operation::TemperatureSet,
    )?;
    let result = current_pool_operation(&state, generation, Operation::TemperatureSet, |pool| {
        pool.temperature_set(
            &request.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            targets,
        )
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_fan_set(
    request: FanRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::FanResult, CommandError> {
    let (generation, printer) = pooled_desktop_printer(&state, &request.name, Operation::FanSet)?;
    ensure_state(
        &state,
        generation,
        &printer,
        &[
            moonraker::PrinterState::Idle,
            moonraker::PrinterState::Printing,
            moonraker::PrinterState::Paused,
            moonraker::PrinterState::Error,
        ],
        Operation::FanSet,
    )?;
    let result = current_pool_operation(&state, generation, Operation::FanSet, |pool| {
        pool.fan_set(
            &request.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            &request.fan,
            request.speed_percent,
        )
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_motion_home(
    name: String,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::MotionResult, CommandError> {
    let (generation, printer) = pooled_desktop_printer(&state, &name, Operation::MotionHome)?;
    ensure_state(
        &state,
        generation,
        &printer,
        &READY_FOR_WORK,
        Operation::MotionHome,
    )?;
    let result = current_pool_operation(&state, generation, Operation::MotionHome, |pool| {
        pool.motion_home(
            &name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            &[moonraker::Axis::X, moonraker::Axis::Y, moonraker::Axis::Z],
        )
    });
    invalidate(&state, &name);
    result
}

#[tauri::command(async)]
fn printer_motion_jog(
    request: JogRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::MotionResult, CommandError> {
    if request.x_millimeters.is_none()
        && request.y_millimeters.is_none()
        && request.z_millimeters.is_none()
    {
        return Err(CommandError::new("jogTargetMissing"));
    }
    let (generation, printer) =
        pooled_desktop_printer(&state, &request.name, Operation::MotionJog)?;
    ensure_state(
        &state,
        generation,
        &printer,
        &READY_FOR_WORK,
        Operation::MotionJog,
    )?;
    let result = current_pool_operation(&state, generation, Operation::MotionJog, |pool| {
        pool.motion_jog(
            &request.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            moonraker::JogDelta {
                x_millimeters: request.x_millimeters,
                y_millimeters: request.y_millimeters,
                z_millimeters: request.z_millimeters,
                feedrate_mm_per_min: request.feedrate_mm_per_min,
            },
        )
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_light_set(
    request: LightRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::LightResult, CommandError> {
    let (generation, printer) = pooled_desktop_printer(&state, &request.name, Operation::LightSet)?;
    ensure_state(
        &state,
        generation,
        &printer,
        &[
            moonraker::PrinterState::Idle,
            moonraker::PrinterState::Printing,
            moonraker::PrinterState::Paused,
            moonraker::PrinterState::Error,
        ],
        Operation::LightSet,
    )?;
    let light_state = if request.on {
        moonraker::LightState::On
    } else {
        moonraker::LightState::Off
    };
    let result = current_pool_operation(&state, generation, Operation::LightSet, |pool| {
        pool.light_set(
            &request.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            &request.light,
            light_state,
        )
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_ams_drying_set(
    request: AmsDryingRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::DryingResult, CommandError> {
    let (generation, printer) =
        pooled_desktop_printer(&state, &request.name, Operation::AmsDrying)?;
    let result = current_pool_operation(&state, generation, Operation::AmsDrying, |pool| {
        pool.ams_drying_set(
            &request.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            request.ams_id,
            &request.drying,
        )
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_device_action(
    request: DeviceActionRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::MotionResult, CommandError> {
    use melt_core::bambu::DeviceAction;
    use moonraker::PrinterState::{Error, Idle, Paused, Printing};
    let (operation, states): (_, &[_]) = match request.action {
        DeviceAction::Airduct { .. } => (Operation::FanSet, &[Idle, Printing, Paused, Error]),
        DeviceAction::SelectExtruder { .. } | DeviceAction::Extrude { .. } => {
            (Operation::MotionJog, &[Idle, Paused])
        }
        _ => (Operation::MotionJog, &[Idle]),
    };
    let (generation, printer) = pooled_desktop_printer(&state, &request.name, operation)?;
    ensure_state(&state, generation, &printer, states, operation)?;
    let result = current_pool_operation(&state, generation, operation, |pool| {
        pool.device_action(
            &request.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            request.action,
        )
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_speed_set(
    request: SpeedRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<moonraker::SpeedResult, CommandError> {
    let (generation, printer) = pooled_desktop_printer(&state, &request.name, Operation::SpeedSet)?;
    ensure_state(
        &state,
        generation,
        &printer,
        &[
            moonraker::PrinterState::Printing,
            moonraker::PrinterState::Paused,
        ],
        Operation::SpeedSet,
    )?;
    let result = current_pool_operation(&state, generation, Operation::SpeedSet, |pool| {
        pool.speed_set(
            &request.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            &request.speed_profile,
        )
    });
    invalidate(&state, &request.name);
    result
}

#[tauri::command(async)]
fn printer_file_download(
    request: FileDownloadRequest,
    app: tauri::AppHandle,
    state: tauri::State<'_, TransferState>,
) -> Result<u64, CommandError> {
    // The save dialog already created the document: remove it again unless
    // the download completes, so a failed one leaves no empty file behind.
    #[cfg(target_os = "android")]
    let mut picked = PickedDocument(Some(&request.destination));
    let printer = desktop_printer(&request.name, Operation::FileDownload)?;
    let destination = std::path::Path::new(&request.destination);
    // Android's destination is a picked document: stage privately, export once complete.
    let parent = if cfg!(target_os = "android") {
        mobile_staging_dir(&app)?
    } else {
        destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."))
            .to_path_buf()
    };
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .map_err(|_| CommandError::of("fileDestinationUnwritable", Operation::FileDownload))?;
    let transfer_id = request
        .transfer_id
        .unwrap_or_else(|| format!("download:{}", request.device_path));
    state.start(&transfer_id);
    let _record = TransferRecord(&state, &transfer_id);
    {
        use tauri::Emitter;
        let _ = app.emit(
            "transfer-progress",
            TransferProgress {
                transfer_id: transfer_id.clone(),
                direction: "download",
                bytes_transferred: 0,
                total_bytes: request.total_bytes,
                complete: false,
            },
        );
    }
    let mut progress = ProgressWriter {
        destination: temporary.as_file_mut(),
        app: app.clone(),
        state: state.inner().clone(),
        transfer_id: transfer_id.clone(),
        total_bytes: request.total_bytes,
        transferred: 0,
        last_report: 0,
    };
    let result = drivers::download_to(
        &printer.driver,
        printer.access_code.as_deref(),
        printer.tls_fingerprint.as_deref(),
        &request.device_path,
        &mut progress,
    )
    .map_err(|error| operation_error(error, Operation::FileDownload));
    drop(progress);
    match result {
        Ok(bytes) => {
            let actual = temporary
                .as_file()
                .metadata()
                .map(|metadata| metadata.len())
                .map_err(|_| CommandError::new("fileIntegrityFailed"))?;
            if actual != bytes
                || request
                    .total_bytes
                    .is_some_and(|expected| expected != actual)
            {
                return Err(CommandError::new("fileIntegrityFailed"));
            }
            temporary
                .as_file_mut()
                .sync_all()
                .map_err(|_| CommandError::new("fileIntegrityFailed"))?;
            // A cancel during the checks above still counts; after this it is refused.
            if !state.commit(&transfer_id) {
                return Err(CommandError::of(
                    "transferCanceled",
                    Operation::FileDownload,
                ));
            }
            #[cfg(target_os = "android")]
            export_picked(
                &app,
                &mut picked,
                temporary.path(),
                request
                    .device_path
                    .rsplit(['/', ':'])
                    .next()
                    .unwrap_or_default(),
                Operation::FileDownload,
            )?;
            #[cfg(not(target_os = "android"))]
            temporary.persist(destination).map_err(|_| {
                CommandError::of("fileDestinationUnwritable", Operation::FileDownload)
            })?;
            use tauri::Emitter;
            let _ = app.emit(
                "transfer-progress",
                TransferProgress {
                    transfer_id: transfer_id.clone(),
                    direction: "download",
                    bytes_transferred: bytes,
                    total_bytes: request.total_bytes,
                    complete: true,
                },
            );
            Ok(bytes)
        }
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "android")]
struct PickedDocument<'a>(Option<&'a str>);

/// Exports `source` to the picked document. The guard is disarmed first:
/// once the export starts Kotlin owns cleanup, and discarding by size could
/// delete an existing document it emptied but failed to restore. That
/// document's previous contents are then published to the library and named
/// in the error.
#[cfg(target_os = "android")]
fn export_picked(
    app: &tauri::AppHandle,
    picked: &mut PickedDocument<'_>,
    source: &std::path::Path,
    name: &str,
    operation: Operation,
) -> Result<(), CommandError> {
    let unwritable = || CommandError::of("fileDestinationUnwritable", operation);
    let destination = picked.0.take().ok_or_else(unwritable)?;
    let root = mobile_library_root(app)?;
    let staging = root.join(".staging");
    std::fs::create_dir_all(&staging).map_err(|_| unwritable())?;
    let backup = tempfile::Builder::new()
        .prefix("export-")
        .tempfile_in(&staging)
        .map_err(|_| unwritable())?
        .into_temp_path();
    crate::android::export_document(source, destination, &backup).map_err(|_| {
        match crate::library::recover_backup(&backup, &root, name) {
            Some(recovered) => {
                CommandError::of("fileDestinationDamaged", operation).with_detail(recovered)
            }
            None => unwritable(),
        }
    })
}

#[cfg(target_os = "android")]
impl Drop for PickedDocument<'_> {
    fn drop(&mut self) {
        if let Some(uri) = self.0 {
            crate::android::discard_document(uri);
        }
    }
}

#[tauri::command(async)]
fn cancel_file_transfer(
    transfer_id: String,
    state: tauri::State<'_, TransferState>,
) -> Result<(), CommandError> {
    state.cancel(&transfer_id)
}

#[tauri::command(async)]
fn printer_file_upload(
    request: FileUploadRequest,
    app: tauri::AppHandle,
) -> Result<u64, CommandError> {
    // Android uploads only from its private library.
    let source = if cfg!(mobile) {
        library_path(&app, &request.source)?
    } else {
        std::path::PathBuf::from(&request.source)
    };
    let printer = desktop_printer(&request.name, Operation::FileUpload)?;
    drivers::upload_file(
        &printer.driver,
        printer.access_code.as_deref(),
        printer.tls_fingerprint.as_deref(),
        &source,
        &request.device_path,
        request.overwrite,
    )
    .map_err(|error| operation_error(error, Operation::FileUpload))
}

#[tauri::command(async)]
fn printer_file_delete(
    request: PrinterFileRequest,
    state: tauri::State<'_, MonitorState>,
) -> Result<(), CommandError> {
    let printer = desktop_printer(&request.name, Operation::FileDelete)?;
    drivers::delete_file(
        &printer.driver,
        printer.access_code.as_deref(),
        printer.tls_fingerprint.as_deref(),
        &request.device_path,
    )
    .map_err(|error| operation_error(error, Operation::FileDelete))?;
    invalidate(&state, &request.name);
    Ok(())
}

#[tauri::command(async)]
fn printer_file_preview(
    request: FilePreviewRequest,
    state: tauri::State<'_, PreviewState>,
) -> Result<FilePreviewResponse, CommandError> {
    let printer = desktop_printer(&request.name, Operation::FileDownload)?;
    let cache_key = preview_cache_key(
        &request,
        &printer.driver.physical_printer_key(&printer.name),
    );
    if let Some(preview) = lookup_preview_cache(&state, &cache_key) {
        return Ok(preview);
    }
    let extension = request
        .device_path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "3mf" | "stl" | "obj") {
        return Err(CommandError::new("thumbnailUnsupported"));
    }
    // Bounds concurrent renders so opening a folder with many thumbnails
    // doesn't peg every core at once; a disk-cache hit above never reaches
    // this, so cached folders stay instant regardless of the limit.
    let _permit = RENDER_SEMAPHORE.acquire();
    if extension == "3mf" {
        let mut thumbnail = Vec::new();
        if drivers::file_thumbnail_to(
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            &request.device_path,
            1,
            &mut thumbnail,
        )
        .is_ok()
            && preview::validate_png(&thumbnail)
        {
            let preview = FilePreviewResponse {
                kind: "png",
                data: STANDARD.encode(thumbnail),
            };
            cache_preview(&state, &cache_key, &preview, true);
            return Ok(preview);
        }
    }
    let mut bytes = Vec::new();
    drivers::download_to(
        &printer.driver,
        printer.access_code.as_deref(),
        printer.tls_fingerprint.as_deref(),
        &request.device_path,
        &mut bytes,
    )
    .map_err(|error| operation_error(error, Operation::FileDownload))?;
    render_preview(&extension, bytes, cache_key, &state, preview::GRID_SIZE)
}

#[tauri::command(async)]
fn library_file_preview(
    request: LibraryPreviewRequest,
    state: tauri::State<'_, PreviewState>,
    app: tauri::AppHandle,
) -> Result<FilePreviewResponse, CommandError> {
    let size = if request.large {
        preview::LARGE_SIZE
    } else {
        preview::GRID_SIZE
    };
    // ponytail: a 3mf's embedded thumbnail is size-independent, so it lands
    // under both keys. Duplicating ~50 KB beats branching the cache lookup on
    // a fact only the renderer downstream knows.
    let cache_key = format!(
        "{}:library:{}:{}:{}:{}x{}",
        PREVIEW_CACHE_VERSION,
        request.path,
        request.size_bytes.unwrap_or_default(),
        request.modified_at.as_deref().unwrap_or_default(),
        size.0,
        size.1
    );
    if let Some(preview) = lookup_preview_cache(&state, &cache_key) {
        return Ok(preview);
    }
    let _permit = RENDER_SEMAPHORE.acquire();
    let absolute = library_path(&app, &request.path)?;
    let png = preview::local_preview(&absolute, size).map_err(preview_error)?;
    let response = FilePreviewResponse {
        kind: "png",
        data: STANDARD.encode(png),
    };
    cache_preview(&state, &cache_key, &response, size == preview::GRID_SIZE);
    Ok(response)
}

/// Bounds concurrent thumbnail work (disk-cache reads and CPU-heavy
/// renders alike) so opening a folder full of models doesn't try to do it
/// all at once. A plain blocking semaphore, since preview generation is
/// synchronous CPU work regardless of the `async` command wrapper.
struct Semaphore {
    count: Mutex<usize>,
    available: Condvar,
    max: usize,
}

struct SemaphorePermit<'a>(&'a Semaphore);

impl Semaphore {
    fn acquire(&self) -> SemaphorePermit<'_> {
        let mut count = self.count.lock().unwrap_or_else(|error| error.into_inner());
        while *count >= self.max {
            count = self
                .available
                .wait(count)
                .unwrap_or_else(|error| error.into_inner());
        }
        *count += 1;
        SemaphorePermit(self)
    }
}

impl Drop for SemaphorePermit<'_> {
    fn drop(&mut self) {
        if let Ok(mut count) = self.0.count.lock() {
            *count -= 1;
            self.0.available.notify_one();
        }
    }
}

static RENDER_SEMAPHORE: LazyLock<Semaphore> = LazyLock::new(|| Semaphore {
    count: Mutex::new(0),
    available: Condvar::new(),
    max: 2,
});

/// Checks the in-memory cache, then falls back to the on-disk thumbnail
/// cache (persisted across app restarts), populating memory on a disk hit.
fn lookup_preview_cache(state: &PreviewState, cache_key: &str) -> Option<FilePreviewResponse> {
    if let Ok(mut cache) = state.cache.lock()
        && let Some(preview) = cache.get(cache_key)
    {
        return Some(preview);
    }
    let preview = read_disk_preview_cache(cache_key)?;
    if let Ok(mut cache) = state.cache.lock() {
        cache.insert(cache_key.to_owned(), preview.clone());
    }
    Some(preview)
}

fn cache_preview(
    state: &PreviewState,
    cache_key: &str,
    preview: &FilePreviewResponse,
    persist: bool,
) {
    if let Ok(mut cache) = state.cache.lock() {
        cache.insert(cache_key.to_owned(), preview.clone());
    }
    if persist {
        write_disk_preview_cache(cache_key, preview);
    }
}

/// Thumbnails cache to disk keyed by a hash of (path, size, mtime) — encoded
/// into `cache_key` by the caller — so re-opening the same folder later, or
/// after restarting the app, never re-pays render cost for an unchanged
/// file. Cache misses or write failures are silently ignored: a thumbnail
/// is a nice-to-have, never worth failing the request over.
/// Android keeps thumbnails in the OS-managed cache directory.
static PREVIEW_CACHE_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

fn preview_cache_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = PREVIEW_CACHE_DIR.get() {
        return Some(dir.clone());
    }
    Some(preferences::preferences_dir().ok()?.join("thumbnails"))
}

fn preview_cache_path(cache_key: &str) -> Option<std::path::PathBuf> {
    let digest = hex(&Sha256::digest(cache_key.as_bytes()));
    Some(preview_cache_dir()?.join(format!("{digest}.png")))
}

fn read_disk_preview_cache(cache_key: &str) -> Option<FilePreviewResponse> {
    let bytes = std::fs::read(preview_cache_path(cache_key)?).ok()?;
    if !preview::validate_png(&bytes) {
        return None;
    }
    Some(FilePreviewResponse {
        kind: "png",
        data: STANDARD.encode(bytes),
    })
}

fn write_disk_preview_cache(cache_key: &str, preview: &FilePreviewResponse) {
    if preview.kind != "png" {
        return;
    }
    let Some(path) = preview_cache_path(cache_key) else {
        return;
    };
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    if let Ok(bytes) = STANDARD.decode(&preview.data) {
        let _ = std::fs::write(path, bytes);
    }
}

#[cfg(test)]
fn extract_3mf_thumbnail(reader: impl Read + std::io::Seek) -> Option<Vec<u8>> {
    preview::extract_3mf_thumbnail(reader)
}

fn preview_error(error: preview::PreviewError) -> CommandError {
    CommandError::new(match error {
        preview::PreviewError::TooLarge => "thumbnailTooLarge",
        preview::PreviewError::Unsupported => "thumbnailUnsupported",
        preview::PreviewError::Unavailable => "libraryUnavailable",
        _ => "thumbnailInvalid",
    })
}

/// Renders (and caches) a model thumbnail from already-in-memory file bytes,
/// shared by the printer-hosted and local-library preview commands, which
/// differ only in how they obtain those bytes. The whole-file size only
/// gates the CPU-heavy rasterizer fallback, not the (cheap) embedded-3mf-
/// thumbnail lookup, so a large sliced project file with a baked-in
/// thumbnail still previews instantly instead of being rejected outright.
fn render_preview(
    extension: &str,
    bytes: Vec<u8>,
    cache_key: String,
    state: &PreviewState,
    size: (usize, usize),
) -> Result<FilePreviewResponse, CommandError> {
    let png = preview::from_bytes(extension, &bytes, size).map_err(preview_error)?;
    let response = FilePreviewResponse {
        kind: "png",
        data: STANDARD.encode(png),
    };
    cache_preview(state, &cache_key, &response, size == preview::GRID_SIZE);
    Ok(response)
}

/// `spawn` succeeds even for a binary the loader then rejects (e.g. one
/// copied out of a flatpak, missing its runtime libraries), so a slicer that
/// exits non-zero this soon is reported as a launch failure.
// ponytail: fixed window; a slicer that crashes later only emits
// `slicer-process-exited`.
const SLICER_STARTUP_GRACE: Duration = Duration::from_millis(1500);

fn failed_during_startup(child: &mut std::process::Child, grace: Duration) -> bool {
    let deadline = Instant::now() + grace;
    loop {
        match child.try_wait() {
            // A clean early exit means the file went to a running instance.
            Ok(Some(status)) => return !status.success(),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            _ => return false,
        }
    }
}

#[tauri::command(async)]
fn open_file_with_slicer(
    request: OpenWithSlicerRequest,
    app: tauri::AppHandle,
    state: tauri::State<'_, SlicerState>,
) -> Result<(), CommandError> {
    let preferences = preferences::Preferences::load().map_err(preferences_error)?;
    // Auto-detected slicers only exist in this merged view until a user
    // explicitly saves one, but the frontend's list (and thus every "open
    // with" menu entry) is built from the same merge, so it must be used
    // here too or every detected-but-unsaved slicer fails to open.
    let slicers = preferences::merge_slicers(&preferences.slicers, &preferences::detect_slicers());
    let slicer = slicers
        .iter()
        .find(|slicer| slicer.enabled && slicer.name == request.slicer)
        .ok_or_else(|| CommandError::new("slicerNotFound"))?;
    let absolute = resolve_absolute_path(&request.path)?;
    let filename = absolute
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("model")
        .to_owned();
    let mut child = std::process::Command::new(&slicer.path)
        .arg(&absolute)
        .spawn()
        .map_err(|_| CommandError::new("slicerLaunchFailed"))?;
    if failed_during_startup(&mut child, SLICER_STARTUP_GRACE) {
        return Err(CommandError::new("slicerLaunchFailed"));
    }
    let pid = child.id();
    let info = SlicerProcessInfo {
        pid,
        slicer: slicer.name.clone(),
        file_name: filename,
    };
    let child = Arc::new(Mutex::new(child));
    state
        .processes
        .lock()
        .map_err(|_| CommandError::new("slicerLaunchFailed"))?
        .insert(
            pid,
            ManagedSlicer {
                child: child.clone(),
                info,
            },
        );
    let processes = state.inner().clone();
    std::thread::spawn(move || {
        let status = child.lock().ok().and_then(|mut child| child.wait().ok());
        if let Ok(mut processes) = processes.processes.lock() {
            processes.remove(&pid);
        }
        let _ = app.emit("slicer-process-exited", serde_json::json!({ "pid": pid, "success": status.is_some_and(|status| status.success()) }));
    });
    Ok(())
}

#[tauri::command(async)]
fn list_slicer_processes(
    state: tauri::State<'_, SlicerState>,
) -> Result<Vec<SlicerProcessInfo>, CommandError> {
    Ok(state
        .processes
        .lock()
        .map_err(|_| CommandError::new("slicerLaunchFailed"))?
        .values()
        .map(|process| process.info.clone())
        .collect())
}

#[tauri::command(async)]
fn stop_slicer_process(pid: u32, state: tauri::State<'_, SlicerState>) -> Result<(), CommandError> {
    let processes = state
        .processes
        .lock()
        .map_err(|_| CommandError::new("slicerLaunchFailed"))?;
    if let Some(process) = processes.get(&pid) {
        process
            .child
            .lock()
            .map_err(|_| CommandError::new("slicerLaunchFailed"))?
            .kill()
            .map_err(|_| CommandError::new("slicerLaunchFailed"))?;
    }
    Ok(())
}

#[tauri::command(async)]
fn printer_emergency_stop(
    name: String,
    state: tauri::State<'_, MonitorState>,
) -> Result<(), CommandError> {
    let printer = desktop_printer(&name, Operation::EmergencyStop)?;
    let result = state
        .pool
        .emergency_stop(
            &name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
        )
        .map_err(|error| operation_error(error, Operation::EmergencyStop));
    invalidate(&state, &name);
    result
}

#[tauri::command(async)]
fn camera_snapshot(
    source: CameraSource,
    quality: Option<StreamQuality>,
    destination: Option<String>,
    #[cfg_attr(not(target_os = "android"), allow(unused_variables))] app: tauri::AppHandle,
    manager: tauri::State<'_, CameraManager>,
) -> Result<CameraSnapshot, CommandError> {
    let subscription = subscribe_source(
        &manager,
        &source,
        quality,
        CameraFrameKind::Jpeg,
        Operation::CameraSnapshot,
    )?;
    let image = if let Some(image) = subscription.fresh_jpeg(Duration::from_secs(2)) {
        image
    } else {
        loop {
            match subscription.recv_timeout(Duration::from_secs(10)) {
                Ok(frame) => {
                    if let CameraFrame::Jpeg(image) = frame.as_ref() {
                        break Arc::clone(image);
                    }
                }
                Err(_) => return Err(CommandError::new("cameraPreviewUnavailable")),
            }
        }
    };
    if let Some(destination) = destination {
        let unwritable =
            |_| CommandError::of("fileDestinationUnwritable", Operation::CameraSnapshot);
        // Android's destination is a picked document: write privately, then copy it there.
        #[cfg(target_os = "android")]
        {
            let mut picked = PickedDocument(Some(&destination));
            let temporary = tempfile::NamedTempFile::new().map_err(unwritable)?;
            std::fs::write(temporary.path(), image.as_ref()).map_err(unwritable)?;
            export_picked(
                &app,
                &mut picked,
                temporary.path(),
                "snapshot.jpg",
                Operation::CameraSnapshot,
            )?;
        }
        #[cfg(not(target_os = "android"))]
        std::fs::write(&destination, image.as_ref()).map_err(unwritable)?;
    }
    Ok(CameraSnapshot {
        data_url: format!("data:image/jpeg;base64,{}", STANDARD.encode(image.as_ref())),
    })
}

#[tauri::command(async)]
fn camera_mjpeg_stream(
    source: CameraSource,
    quality: Option<StreamQuality>,
    viewers: tauri::State<'_, CameraViewers>,
    manager: tauri::State<'_, CameraManager>,
) -> Result<CameraStream, CommandError> {
    let subscription = subscribe_source(
        &manager,
        &source,
        quality,
        CameraFrameKind::Jpeg,
        Operation::CameraStream,
    )?;
    start_camera_server(subscription, &viewers, CameraProxyFormat::Mjpeg)
        .map(|(viewer_id, url)| CameraStream { viewer_id, url })
}

#[tauri::command(async)]
fn camera_h264_stream(
    source: CameraSource,
    quality: Option<StreamQuality>,
    viewers: tauri::State<'_, CameraViewers>,
    manager: tauri::State<'_, CameraManager>,
) -> Result<CameraH264Stream, CommandError> {
    let subscription = subscribe_source(
        &manager,
        &source,
        quality,
        CameraFrameKind::H264,
        Operation::CameraStream,
    )?;
    let codec = subscription
        .h264_parameters()
        .and_then(|parameters| h264_codec(&parameters.sps))
        .ok_or_else(|| {
            CommandError::new("cameraPreviewUnavailable")
                .with_detail("camera SDP has no usable H.264 codec parameters")
        })?;
    start_camera_server(subscription, &viewers, CameraProxyFormat::H264).map(|(viewer_id, url)| {
        CameraH264Stream {
            viewer_id,
            url,
            codec,
        }
    })
}

#[tauri::command(async)]
fn camera_webrtc_offer(
    source: CameraSource,
    quality: Option<StreamQuality>,
    offer: String,
    viewers: tauri::State<'_, CameraViewers>,
    manager: tauri::State<'_, CameraManager>,
) -> Result<CameraWebRtcAnswer, CommandError> {
    let subscription = subscribe_source(
        &manager,
        &source,
        quality,
        CameraFrameKind::H264,
        Operation::CameraStream,
    )?;
    let (sdp, session) = webrtc_camera::start(subscription, offer)
        .map_err(|error| CommandError::new("cameraPreviewUnavailable").with_detail(error))?;
    let viewer_id = viewers.insert(Viewer::WebRtc(session))?;
    Ok(CameraWebRtcAnswer {
        viewer_id,
        kind: "answer",
        sdp,
    })
}

/// Stops one viewer, or all of them when `viewer_id` is absent (used once
/// at start-up to clear sessions orphaned by a webview reload).
#[tauri::command(async)]
fn camera_viewer_stop(viewer_id: Option<String>, viewers: tauri::State<'_, CameraViewers>) {
    viewers.stop(viewer_id.as_deref());
}

#[tauri::command(async)]
fn camera_list() -> Result<Vec<cameras::CameraSummary>, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    cameras::list(dir).map_err(|_| unreadable_config())
}

/// Saves only after decoding one live frame with the given credentials.
#[tauri::command(async)]
fn camera_add(request: cameras::CameraRequest) -> Result<cameras::CameraSummary, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    cameras::create(dir, &SystemKeychain, request, cameras::verify).map_err(camera_error)
}

/// An empty password keeps the stored one. Verifies only when the
/// connection details change.
#[tauri::command(async)]
fn camera_edit(
    name: String,
    request: cameras::CameraRequest,
) -> Result<cameras::CameraSummary, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    cameras::update(dir, &SystemKeychain, &name, request, cameras::verify).map_err(camera_error)
}

#[tauri::command(async)]
fn camera_remove(name: String) -> Result<cameras::CameraRemoveResult, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    cameras::remove(dir, &SystemKeychain, &name).map_err(camera_error)
}

#[tauri::command(async)]
fn camera_link(
    camera: String,
    printer: String,
    select: bool,
) -> Result<cameras::CameraSummary, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    cameras::link(dir, &printer, &camera, select).map_err(camera_error)
}

#[tauri::command(async)]
fn camera_unlink(camera: String, printer: String) -> Result<cameras::CameraSummary, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    cameras::unlink(dir, &printer, &camera).map_err(camera_error)
}

/// `camera: None` selects the printer's built-in feed.
#[tauri::command(async)]
fn camera_select(
    printer: String,
    camera: Option<String>,
) -> Result<cameras::SelectedFeed, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    cameras::select(dir, &printer, camera.as_deref()).map_err(camera_error)
}

fn camera_error(error: cameras::CameraError) -> CommandError {
    use cameras::CameraError as E;
    let code = match &error {
        E::MissingName => "profileMissingName",
        E::InvalidName => "profileInvalidName",
        E::InvalidHost => "profileInvalidHost",
        E::UnknownDriver(_) | E::InvalidQuality => "profileInvalid",
        E::InvalidUsername => "cameraInvalidUsername",
        E::InvalidPassword => "cameraInvalidPassword",
        E::InvalidPort => "cameraInvalidPort",
        E::InvalidTimeout => "cameraInvalidTimeout",
        E::NotFound(_) => "cameraNotFound",
        E::AlreadyExists(_) => "cameraExists",
        E::PrinterNotFound(_) => "profileNotFound",
        E::NotLinked { .. } => "cameraNotLinked",
        E::Authentication => "cameraAuthFailed",
        E::DigestRequired => "cameraDigestRequired",
        E::Connect(_) | E::Stream(_) => {
            // Neither carries credentials: I/O errors and RTSP status lines.
            return CommandError::new("cameraUnreachable").with_detail(error.to_string());
        }
        E::Timeout => "cameraTimeout",
        E::UnsupportedCodec => "cameraUnsupportedCodec",
        E::MissingSecret => "cameraPasswordUnavailable",
        E::Secret(_) | E::RollbackFailed => "keychainFailed",
        E::Config(_) => "configUnwritable",
    };
    CommandError::new(code)
}

fn subscribe_source(
    manager: &CameraManager,
    source: &CameraSource,
    quality: Option<StreamQuality>,
    kind: CameraFrameKind,
    operation: Operation,
) -> Result<CameraSubscription, CommandError> {
    match source {
        CameraSource::Printer(name) => {
            let printer = desktop_printer(name, operation)?;
            subscribe_camera(manager, &printer, kind, operation)
        }
        CameraSource::Camera(name) => {
            let dir = config_dir().map_err(|_| unreadable_config())?;
            let camera = cameras::resolve(dir, &SystemKeychain, name).map_err(camera_error)?;
            manager
                .subscribe_external(camera, quality.unwrap_or_default(), kind)
                .map_err(camera_error)
        }
    }
}

/// Serves one subscription on a loopback URL with an unguessable path and
/// registers it as a viewer. Returns `(viewer_id, url)`.
fn start_camera_server(
    subscription: CameraSubscription,
    viewers: &CameraViewers,
    format: CameraProxyFormat,
) -> Result<(String, String), CommandError> {
    let unavailable = || CommandError::new("cameraPreviewUnavailable");
    let mut token = [0_u8; 16];
    rand_bytes(&mut token).map_err(|_| unavailable())?;
    let path = format!("/stream/{}", hex(&token));

    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| unavailable())?;
    let address = listener.local_addr().map_err(|_| unavailable())?;
    listener.set_nonblocking(true).map_err(|_| unavailable())?;
    let stop = Arc::new(AtomicBool::new(false));
    let viewer_id = viewers.insert(Viewer::Proxy(Arc::clone(&stop)))?;
    let expected = path.clone();
    let viewers = viewers.clone();
    let id = viewer_id.clone();
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((socket, _)) => {
                    match format {
                        CameraProxyFormat::Mjpeg => {
                            proxy_camera_stream(&subscription, socket, &expected, &stop);
                        }
                        CameraProxyFormat::H264 => {
                            proxy_h264_stream(&subscription, socket, &expected, &stop);
                        }
                    }
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        viewers.stop(Some(&id));
    });
    Ok((
        viewer_id,
        format!("http://127.0.0.1:{}{path}", address.port()),
    ))
}

fn h264_codec(sps: &[u8]) -> Option<String> {
    (sps.len() >= 4 && sps[0] & 0x1f == 7)
        .then(|| format!("avc1.{:02x}{:02x}{:02x}", sps[1], sps[2], sps[3]))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn proxy_camera_stream(
    subscription: &CameraSubscription,
    mut socket: TcpStream,
    expected: &str,
    stop: &AtomicBool,
) {
    if !camera_viewer_authorized(&mut socket, expected) {
        let _ = socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    if socket
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        )
        .is_ok()
    {
        while !stop.load(Ordering::Acquire) {
            let frame = match subscription.recv_timeout(Duration::from_secs(1)) {
                Ok(frame) => frame,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let CameraFrame::Jpeg(jpeg) = frame.as_ref() else {
                continue;
            };
            let header = format!(
                "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                jpeg.len()
            );
            if socket.write_all(header.as_bytes()).is_err()
                || socket.write_all(jpeg).is_err()
                || socket.write_all(b"\r\n").is_err()
            {
                break;
            }
        }
    }
}

const H264_FRAME_HEADER_LEN: usize = 13;

fn h264_frame_header(
    length: u32,
    timestamp_us: u64,
    keyframe: bool,
) -> [u8; H264_FRAME_HEADER_LEN] {
    let mut header = [0; H264_FRAME_HEADER_LEN];
    header[..4].copy_from_slice(&length.to_be_bytes());
    header[4..12].copy_from_slice(&timestamp_us.to_be_bytes());
    header[12] = u8::from(keyframe);
    header
}

fn proxy_h264_stream(
    subscription: &CameraSubscription,
    mut socket: TcpStream,
    expected: &str,
    stop: &AtomicBool,
) {
    if !camera_viewer_authorized(&mut socket, expected) {
        let _ = socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    if socket
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        )
        .is_err()
    {
        return;
    }
    let started = Instant::now();
    let mut last_timestamp = 0_u64;
    while !stop.load(Ordering::Acquire) {
        let frame = match subscription.recv_timeout(Duration::from_secs(1)) {
            Ok(frame) => frame,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let CameraFrame::H264(access_unit) = frame.as_ref() else {
            continue;
        };
        let Some(annex_b) = access_unit.annex_b.as_deref() else {
            continue;
        };
        let Ok(length) = u32::try_from(annex_b.len()) else {
            break;
        };
        let timestamp = u64::try_from(started.elapsed().as_micros())
            .unwrap_or(u64::MAX)
            .max(last_timestamp.saturating_add(1));
        last_timestamp = timestamp;
        let header = h264_frame_header(length, timestamp, access_unit.keyframe);
        if socket.write_all(&header).is_err() || socket.write_all(annex_b).is_err() {
            break;
        }
    }
}

fn subscribe_camera(
    manager: &CameraManager,
    printer: &DesktopPrinter,
    kind: CameraFrameKind,
    operation: Operation,
) -> Result<CameraSubscription, CommandError> {
    let drivers::Profile::Bambu(profile) = &printer.driver else {
        return Err(CommandError::new("cameraPreviewUnavailable"));
    };
    let capabilities = melt_core::bambu::Client::new(profile.clone())
        .runtime_capabilities(
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
        )
        .ok();
    manager
        .subscribe(
            profile,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
            Duration::from_secs(10),
            kind,
            capabilities.as_ref(),
        )
        .map_err(|error| operation_error(DriverError::Camera(error), operation))
}

/// Reads the viewer's request from a freshly accepted socket and checks its
/// token.
///
/// The listener polls in non-blocking mode, which accepted sockets inherit on
/// macOS and Windows but not on Linux. Reading the request and streaming frames
/// both rely on blocking I/O, so the socket is switched back before first use.
fn camera_viewer_authorized(socket: &mut TcpStream, expected: &str) -> bool {
    let _ = socket.set_nonblocking(false);
    let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = [0; 4096];
    let read = socket.read(&mut request).unwrap_or_default();
    camera_preview_request(&request[..read], expected)
}

fn camera_preview_request(request: &[u8], expected: &str) -> bool {
    let Ok(request) = std::str::from_utf8(request) else {
        return false;
    };
    // Any local process can reach a loopback port and forge a Host header, so the
    // unguessable path is what actually authenticates the webview.
    let Some(target) = request
        .strip_prefix("GET ")
        .and_then(|line| line.split(' ').next())
    else {
        return false;
    };
    target.len() == expected.len() && target.as_bytes().ct_eq(expected.as_bytes())
}

trait ConstantTimeEq {
    fn ct_eq(&self, other: &Self) -> bool;
}

impl ConstantTimeEq for [u8] {
    fn ct_eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .zip(other)
                .fold(0, |difference, (left, right)| difference | (left ^ right))
                == 0
    }
}

#[tauri::command(async)]
fn diagnostics_report(
    monitor: tauri::State<'_, MonitorState>,
    firmware: tauri::State<'_, FirmwareUpdateState>,
    camera: tauri::State<'_, CameraManager>,
    playback: diagnostics::PlaybackRequest,
) -> Result<diagnostics::Report, CommandError> {
    let generation = monitor.pool.lifecycle_generation();
    // Profile names are normalized lowercase; match the webview's keys alike.
    let lowercase = |entries: std::collections::BTreeMap<String, diagnostics::PlaybackReport>| {
        entries
            .into_iter()
            .map(|(name, report)| (name.to_ascii_lowercase(), report))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let printer_playback = lowercase(playback.printers);
    let camera_playback = lowercase(playback.cameras);
    let config = Config::load().map_err(|_| unreadable_config())?;
    let profiles = config.sorted_profiles();
    let base = diagnostics::report(profiles.iter().map(|profile| profile.profile.clone()));
    let owners = camera.statuses();
    let mut bambu_reports = Vec::new();
    for (index, named) in profiles.iter().enumerate() {
        let Ok(driver) = drivers::profile(&named.profile) else {
            continue;
        };
        let drivers::Profile::Bambu(profile) = &driver else {
            continue;
        };
        let kind = driver.driver();
        let access_code = access_code(&named.profile.driver, &named.name, kind)
            .ok()
            .flatten();
        let fingerprint = tls_fingerprint(
            &named.profile.driver,
            &named.name,
            kind,
            named.profile.insecure,
        )
        .ok()
        .flatten();
        let capabilities = monitor
            .pool
            .with_current_generation(generation, |pool| {
                pool.bambu_runtime_capabilities(
                    &named.name,
                    &driver,
                    access_code.as_deref(),
                    fingerprint.as_deref(),
                )
            })
            .and_then(|result| result.ok().flatten())
            .unwrap_or_else(|| profile.default_capabilities());
        let selection = melt_core::bambu::select_camera_transport(profile.host(), &capabilities);
        let key = driver.physical_printer_key(&named.name);
        let owner = owners.iter().find(|owner| owner.printer_key == key);
        let update_report = firmware.entries.lock().ok().and_then(|entries| {
            entries
                .get(&named.name)
                .map(|cached| cached.entry.report.clone())
        });
        let mut report = diagnostics::bambu_compatibility_report_with_updates(
            index + 1,
            &capabilities,
            &selection,
            fingerprint.is_some(),
            owner,
            update_report.as_ref(),
        );
        report.camera.playback = printer_playback.get(&named.name).map(|playback| {
            diagnostics::redact_playback(
                playback,
                &[&named.name, &named.profile.host, &named.profile.serial],
            )
        });
        bambu_reports.push(report);
    }
    let dir = config_dir().map_err(|_| unreadable_config())?;
    let cameras = cameras::list(dir).map_err(|_| unreadable_config())?;
    let mut report = diagnostics::with_bambu(base, bambu_reports);
    report.cameras = cameras
        .iter()
        .enumerate()
        .map(|(index, summary)| {
            diagnostics::external_camera_report(
                index + 1,
                summary,
                &owners,
                camera_playback.get(&summary.name),
            )
        })
        .collect();
    Ok(report)
}

fn desktop_printer(name: &str, operation: Operation) -> Result<DesktopPrinter, CommandError> {
    let name = name.to_ascii_lowercase();
    let config = Config::load().map_err(|_| unreadable_config())?;
    let profile = config
        .get_profile(&name)
        .cloned()
        .ok_or_else(|| CommandError::new("profileNotFound"))?;
    let driver = drivers::profile(&profile).map_err(|_| CommandError::new("profileInvalid"))?;
    let driver_kind = driver.driver();
    if !driver.capabilities().supports(operation) {
        return Err(CommandError::of("driverUnsupported", operation));
    }
    let access_code = access_code(&profile.driver, &name, driver_kind)?;
    let tls_fingerprint = tls_fingerprint(&profile.driver, &name, driver_kind, profile.insecure)?;
    Ok(DesktopPrinter {
        name,
        driver,
        access_code,
        tls_fingerprint,
    })
}

fn pooled_desktop_printer(
    state: &MonitorState,
    name: &str,
    operation: Operation,
) -> Result<(u64, DesktopPrinter), CommandError> {
    let generation = state.pool.lifecycle_generation();
    desktop_printer(name, operation).map(|printer| (generation, printer))
}

fn access_code(
    driver: &str,
    name: &str,
    driver_kind: drivers::Driver,
) -> Result<Option<String>, CommandError> {
    access_code_in(&SystemKeychain, cfg!(mobile), driver, name, driver_kind)
}

fn access_code_in(
    store: &impl SecretStore,
    mobile: bool,
    driver: &str,
    name: &str,
    driver_kind: drivers::Driver,
) -> Result<Option<String>, CommandError> {
    match store.get(SERVICE, &account(driver, name, "access-code")) {
        Ok(access_code) => Ok(Some(access_code)),
        Err(SecretError::NotFound) if driver_kind.requires_access_code() => {
            Err(CommandError::new("accessCodeUnavailable"))
        }
        Err(SecretError::NotFound) => Ok(None),
        // Keyless trusted-LAN Moonraker must work on a desktop with no
        // keyring. Android's sealed store always exists, so a failure there
        // is a real one, not a keyless profile.
        Err(SecretError::Unavailable(_))
            if driver_kind == drivers::Driver::Moonraker && !mobile =>
        {
            Ok(None)
        }
        Err(SecretError::Unavailable(_)) => Err(CommandError::new("keychainFailed")),
    }
}

fn tls_fingerprint(
    driver: &str,
    name: &str,
    driver_kind: drivers::Driver,
    insecure: bool,
) -> Result<Option<String>, CommandError> {
    if driver_kind != drivers::Driver::BambuLan || insecure {
        return Ok(None);
    }
    SystemKeychain
        .get(SERVICE, &account(driver, name, "tls-fingerprint"))
        .map(Some)
        .map_err(|_| CommandError::new("tlsCredentialsUnavailable"))
}

/// A cached entry is up to one poll interval stale, so an action the user just
/// confirmed would otherwise be reported against the pre-action state.
fn invalidate(state: &MonitorState, name: &str) {
    if let Ok(mut entries) = state.entries.lock() {
        entries.remove(&name.to_ascii_lowercase());
    }
}

/// States that accept a new job, motion or a temperature target. A job that
/// failed leaves both drivers in `Error` with the device ready, and `Status`
/// cannot tell that from a device fault, so a faulted printer's own refusal of
/// the command is the backstop.
const READY_FOR_WORK: [moonraker::PrinterState; 2] = [
    moonraker::PrinterState::Idle,
    moonraker::PrinterState::Error,
];

fn ensure_state(
    state: &MonitorState,
    generation: u64,
    printer: &DesktopPrinter,
    allowed: &[moonraker::PrinterState],
    operation: Operation,
) -> Result<(), CommandError> {
    if !state.pool.is_current_generation(generation) {
        return Err(stale(&state.pool, generation));
    }
    if let Ok(entries) = state.entries.lock()
        && let Some(cached) = entries.get(&printer.name)
        // A reading from before a suspend says nothing about the printer now.
        && !cached.invalidated
        && !cached.entry.stale
        && cached.sampled_at.elapsed() <= Duration::from_secs(5)
        && let Some(status) = cached.entry.status.as_ref()
        && cached.entry.error.is_none()
    {
        return check_allowed_state(status.state, allowed, operation);
    }

    let status = state
        .pool
        .status_if_current(
            generation,
            &printer.name,
            &printer.driver,
            printer.access_code.as_deref(),
            printer.tls_fingerprint.as_deref(),
        )
        .ok_or_else(|| stale(&state.pool, generation))?
        .map_err(|error| operation_error(error, operation))?;
    check_allowed_state(status.state, allowed, operation)
}

/// Why an operation admitted in `generation` was refused: Melt lost the
/// network meanwhile (Android went to the background), or the profile changed.
fn stale(pool: &ConnectionPool, generation: u64) -> CommandError {
    if pool.cleared_since(generation) {
        network_unavailable()
    } else {
        CommandError::new("profileNotFound")
    }
}

fn current_pool_operation<T>(
    state: &MonitorState,
    generation: u64,
    operation: Operation,
    run: impl FnOnce(&ConnectionPool) -> Result<T, DriverError>,
) -> Result<T, CommandError> {
    state
        .pool
        .with_current_generation(generation, run)
        .ok_or_else(|| stale(&state.pool, generation))?
        .map_err(|error| operation_error(error, operation))
}

fn check_allowed_state(
    state: moonraker::PrinterState,
    allowed: &[moonraker::PrinterState],
    operation: Operation,
) -> Result<(), CommandError> {
    if allowed.contains(&state) {
        return Ok(());
    }
    Err(CommandError {
        code: "printerWrongState",
        operation: Some(operation_slug(operation)),
        state: Some(state_slug(state)),
        detail: None,
    })
}

fn state_slug(state: moonraker::PrinterState) -> &'static str {
    match state {
        moonraker::PrinterState::Idle => "idle",
        moonraker::PrinterState::Printing => "printing",
        moonraker::PrinterState::Paused => "paused",
        moonraker::PrinterState::Error => "error",
        moonraker::PrinterState::Unknown => "unknown",
    }
}

fn operation_slug(operation: Operation) -> &'static str {
    match operation {
        Operation::Status => "status",
        Operation::FileList => "fileList",
        Operation::JobPause => "jobPause",
        Operation::JobResume => "jobResume",
        Operation::JobCancel => "jobCancel",
        Operation::JobSkipObject => "jobSkipObject",
        Operation::JobStart => "jobStart",
        Operation::EmergencyStop => "emergencyStop",
        Operation::CameraSnapshot => "cameraSnapshot",
        Operation::CameraStream => "cameraStream",
        Operation::TemperatureSet => "temperatureSet",
        Operation::FanSet => "fanSet",
        Operation::MotionHome => "motionHome",
        Operation::MotionJog => "motionJog",
        Operation::LightSet => "lightSet",
        Operation::SpeedSet => "speedSet",
        Operation::AmsDrying => "amsDrying",
        Operation::FileDownload => "fileDownload",
        Operation::FileUpload => "fileUpload",
        Operation::FileDelete => "fileDelete",
        Operation::Verify => "verification",
        Operation::FirmwareUpdateCheck => "firmwareUpdateCheck",
        _ => "operation",
    }
}

fn operation_error(error: DriverError, operation: Operation) -> CommandError {
    let code = match error {
        DriverError::Unknown(_) | DriverError::InvalidProfile(_) | DriverError::InvalidTimeout => {
            return CommandError::new("profileInvalid");
        }
        DriverError::UnsupportedOperation(_, _)
        | DriverError::Moonraker(melt_core::moonraker::Error::Unsupported(_))
        | DriverError::Bambu(melt_core::bambu::TransportError::Unsupported(_)) => {
            "driverUnsupported"
        }
        DriverError::Moonraker(melt_core::moonraker::Error::Authentication)
        | DriverError::Bambu(
            melt_core::bambu::TransportError::Authentication
            | melt_core::bambu::TransportError::Pin(_),
        ) => "printerAuthFailed",
        DriverError::Bambu(melt_core::bambu::TransportError::UnsignedCommand) => {
            "printerSigningRequired"
        }
        DriverError::Bambu(melt_core::bambu::TransportError::AuthorizationRequired(_)) => {
            "printerSigningRequired"
        }
        DriverError::Bambu(melt_core::bambu::TransportError::AuthorizationConflict(_)) => {
            "printerAuthorizationConflict"
        }
        DriverError::Moonraker(melt_core::moonraker::Error::Timeout)
        | DriverError::Bambu(melt_core::bambu::TransportError::Timeout) => "printerTimeout",
        DriverError::Moonraker(melt_core::moonraker::Error::UpdateRefreshRejected) => {
            "firmwareRefreshRejected"
        }
        DriverError::Moonraker(melt_core::moonraker::Error::FileAlreadyExists)
        | DriverError::Bambu(melt_core::bambu::TransportError::FileAlreadyExists) => {
            "printerFileExists"
        }
        DriverError::Camera(melt_core::bambu::CameraError::MissingAccessCode) => {
            "cameraAccessCodeUnavailable"
        }
        DriverError::Camera(
            melt_core::bambu::CameraError::Pin(_)
            | melt_core::bambu::CameraError::MissingCertificate,
        ) => "cameraTlsFailed",
        DriverError::Camera(
            error @ (melt_core::bambu::CameraError::LiveViewDisabled
            | melt_core::bambu::CameraError::LiveViewRejected),
        ) => {
            return CommandError::of("cameraPreviewUnavailable", operation)
                .with_detail(error.to_string());
        }
        DriverError::Moonraker(_) | DriverError::Bambu(_) | DriverError::Camera(_) => {
            "printerOperationFailed"
        }
    };
    let failure = CommandError::of(code, operation);
    match error {
        DriverError::Bambu(
            reason @ (melt_core::bambu::TransportError::StartUnconfirmed
            | melt_core::bambu::TransportError::StartAborted
            | melt_core::bambu::TransportError::ReadOnlyStorage
            | melt_core::bambu::TransportError::InsufficientStorage),
        ) => failure.with_detail(reason.to_string()),
        // The driver has already reduced the printer's reason to one bounded
        // line without control characters.
        DriverError::Moonraker(melt_core::moonraker::Error::HttpStatus(_, Some(reason))) => {
            failure.with_detail(reason)
        }
        _ => failure,
    }
}

#[tauri::command(async)]
fn remove_configured_printer(
    name: String,
    state: tauri::State<'_, MonitorState>,
    firmware_state: tauri::State<'_, FirmwareUpdateState>,
) -> Result<profiles::RemoveResult, CommandError> {
    let dir = config_dir().map_err(|_| unreadable_config())?;
    let result = profiles::remove(dir, &SystemKeychain, &name).map_err(create_error)?;
    state.pool.remove(&name);
    invalidate(&state, &name);
    invalidate_firmware_updates(&firmware_state, &name);
    Ok(result)
}

pub fn run() {
    let pool = Arc::new(ConnectionPool::default());
    let monitor_state = MonitorState {
        pool: pool.clone(),
        ..MonitorState::default()
    };
    let firmware_update_state = FirmwareUpdateState {
        entries: Arc::default(),
        pool,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(monitor_state)
        .manage(firmware_update_state)
        .manage(PresenceState::default())
        .manage(CameraManager::default())
        .manage(CameraViewers::default())
        .manage(PreviewState::default())
        .manage(LibraryWatchState::default())
        .manage(TransferState::default())
        .manage(SlicerState::default())
        .manage(Arc::new(melt_core::plugs::manager::PlugManager::default()))
        .manage(plugs::SharedSchedule::default())
        .setup(|app| {
            // Before any profile or preference load. If Android cannot resolve
            // them, config access reports unreadable instead of guessing a path.
            #[cfg(mobile)]
            {
                if let Ok(dir) = app.path().app_config_dir() {
                    melt_core::config::set_app_config_dir(dir);
                }
                if let Ok(dir) = app.path().app_cache_dir() {
                    let _ = PREVIEW_CACHE_DIR.set(dir.join("thumbnails"));
                    // The system temp folder is not writable by apps on Android.
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = tempfile::env::override_temp_dir(&dir);
                }
                // Anything still staged was cut off by a crash or a kill.
                if let Ok(staging) = mobile_staging_dir(app.handle()) {
                    let _ = std::fs::remove_dir_all(&staging);
                }
            }
            let _ = APP.set(app.handle().clone());
            let state = app.state::<MonitorState>().inner().clone();
            let presence = app.state::<PresenceState>().inner().clone();
            start_monitor_worker(app.handle().clone(), state, presence.clone());
            let plug_manager = app
                .state::<Arc<melt_core::plugs::manager::PlugManager>>()
                .inner()
                .clone();
            let plug_schedule = app.state::<plugs::SharedSchedule>().inner().clone();
            plugs::start_poller(app.handle().clone(), plug_manager, plug_schedule);
            start_presence_worker(app.handle().clone(), presence);
            let firmware_state = app.state::<FirmwareUpdateState>().inner().clone();
            start_firmware_update_worker(app.handle().clone(), firmware_state);
            Ok(())
        })
        .manage(PreferencesState::default())
        .invoke_handler({
            let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
                app_info,
                get_preferences,
                update_notification_preferences,
                update_firmware_catalogue_preferences,
                #[cfg(desktop)]
                save_slicer,
                #[cfg(desktop)]
                set_slicer_enabled,
                #[cfg(desktop)]
                remove_slicer,
                #[cfg(desktop)]
                detect_slicers,
                configured_printers,
                registered_drivers,
                discover_printers,
                printer_capabilities,
                monitored_printers,
                cached_monitoring,
                cached_firmware_updates,
                printer_firmware_updates,
                printer_public_firmware_catalogue,
                probe_keychain,
                printer_status,
                create_configured_printer,
                update_configured_printer,
                preview_printer_tls,
                refresh_printer_tls,
                printer_files,
                library_files,
                library_delete_file,
                library_add_file,
                library_file_preview,
                set_library_path,
                print_library_file,
                inspect_library_print,
                inspect_printer_print,
                printer_job_action,
                printer_temperature_set,
                printer_fan_set,
                printer_motion_home,
                printer_motion_jog,
                printer_light_set,
                printer_ams_drying_set,
                printer_speed_set,
                printer_device_action,
                printer_file_download,
                cancel_file_transfer,
                printer_file_upload,
                printer_file_delete,
                printer_file_preview,
                #[cfg(desktop)]
                open_file_with_slicer,
                #[cfg(desktop)]
                list_slicer_processes,
                #[cfg(desktop)]
                stop_slicer_process,
                printer_emergency_stop,
                camera_snapshot,
                camera_mjpeg_stream,
                camera_h264_stream,
                camera_webrtc_offer,
                camera_viewer_stop,
                camera_list,
                camera_add,
                camera_edit,
                camera_remove,
                camera_link,
                camera_unlink,
                camera_select,
                plugs::plug_list,
                plugs::plug_add,
                plugs::plug_edit,
                plugs::plug_remove,
                plugs::plug_link,
                plugs::plug_unlink,
                plugs::plug_status,
                plugs::plug_set_power,
                plugs::plug_observations,
                diagnostics_report,
                remove_configured_printer,
                network_access,
                request_network_access,
                leave_app,
                notification_access,
                request_notification_access
            ];
            move |invoke| {
                let command = invoke.message.command();
                let mobile = cfg!(mobile);
                if mobile && !MOBILE_COMMANDS.contains(&command) {
                    invoke
                        .resolver
                        .reject(CommandError::new("unsupportedOnAndroid"));
                    return true;
                }
                if !allowed_now(command, LIFECYCLE.access(), mobile) {
                    invoke
                        .resolver
                        .reject(CommandError::new("networkUnavailable"));
                    return true;
                }
                handler(invoke)
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Melt");
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn slicer_startup_crash_is_detected() {
        use std::{process::Command, time::Duration};
        let grace = Duration::from_millis(300);
        let spawn = |script| Command::new("sh").args(["-c", script]).spawn().unwrap();
        // A slicer whose libraries are missing dies straight away.
        assert!(super::failed_during_startup(&mut spawn("exit 127"), grace));
        // Handing the file to an already-running instance exits cleanly.
        assert!(!super::failed_during_startup(&mut spawn("exit 0"), grace));
        let mut running = spawn("sleep 5");
        assert!(!super::failed_during_startup(&mut running, grace));
        running.kill().unwrap();
        running.wait().unwrap();
    }

    #[test]
    fn breadcrumbs_start_at_library_folder() {
        use std::path::Path;
        let names = |path, lib| {
            super::library_breadcrumbs(Path::new(path), Path::new(lib))
                .into_iter()
                .map(|crumb| crumb.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("/home/u/Documents/Melt/a/b", "/home/u/Documents/Melt"),
            ["Melt", "a", "b"]
        );
        assert_eq!(
            names("/home/u/Documents/Melt", "/home/u/Documents/Melt"),
            ["Melt"]
        );
        assert_eq!(names("/tmp/x", "/home/u/Documents/Melt"), ["/", "tmp", "x"]);
    }

    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };

    use melt_core::{
        cameras::CameraError,
        drivers::{self, Operation},
        firmware_updates::{FirmwareUpdateReport, FirmwareUpdateSource},
        moonraker,
    };

    use super::{
        CachedFirmwareUpdate, CachedMonitor, CameraViewers, DesktopPrinter,
        FIRMWARE_UPDATE_STALE_AFTER, FirmwareUpdateEntry, FirmwareUpdateState,
        MonitorConnectionState, MonitorEntry, MonitorState, PresenceCache, PresenceState, Profile,
        STATUS_CACHE_HEARTBEAT, StatusCacheThrottle, Viewer, cached_monitor_entry_at,
        cached_ui_monitor_entry, camera_error, camera_preview_request, camera_viewer_authorized,
        current_firmware_entry, ensure_state, extract_3mf_thumbnail, h264_codec, h264_frame_header,
        invalidate_firmware_updates, load_status_cache_from, monitor_connection_state,
        operation_error, profile_with_observed_model, retain_firmware_update_failure,
        save_status_cache_to, stale_snapshot, store_firmware_update, suspend_monitoring,
    };

    const TOKEN: &str = "/stream/0123456789abcdef0123456789abcdef";

    fn firmware_entry() -> FirmwareUpdateEntry {
        FirmwareUpdateEntry {
            profile: "printer".into(),
            driver: "moonraker".into(),
            report: FirmwareUpdateReport::unsupported(
                FirmwareUpdateSource::MoonrakerUpdateManager,
                "test",
                "test",
            ),
            sources: Vec::new(),
            checked_at: "2026-09-19T12:00:00Z".into(),
            stale: false,
            error: None,
        }
    }

    #[test]
    fn firmware_cache_suppresses_unchanged_entries_and_invalidates_by_name() {
        let state = FirmwareUpdateState::default();
        let generation = state.pool.lifecycle_generation();
        let entry = firmware_entry();

        assert!(store_firmware_update(
            &state,
            "printer",
            generation,
            entry.clone()
        ));
        assert!(!store_firmware_update(&state, "printer", generation, entry));
        invalidate_firmware_updates(&state, "Printer");
        assert!(state.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn firmware_cache_marks_old_and_failed_results_stale_without_losing_them() {
        let state = FirmwareUpdateState::default();
        state.entries.lock().unwrap().insert(
            "printer".into(),
            CachedFirmwareUpdate {
                checked_at: Instant::now() - FIRMWARE_UPDATE_STALE_AFTER - Duration::from_secs(1),
                generation: state.pool.lifecycle_generation(),
                entry: firmware_entry(),
            },
        );
        let aged = {
            let entries = state.entries.lock().unwrap();
            current_firmware_entry(entries.get("printer").unwrap())
        };
        assert!(aged.stale);

        let error = super::CommandError::new("printerTimeout");
        let (failed, changed) = retain_firmware_update_failure(&state, "printer", &error).unwrap();
        assert!(changed);
        assert!(failed.stale);
        assert_eq!(failed.error, Some(error));
        assert_eq!(failed.report, firmware_entry().report);
    }

    #[test]
    fn moonraker_timeouts_use_the_stable_printer_timeout_code() {
        let error = operation_error(
            drivers::DriverError::Moonraker(moonraker::Error::Timeout),
            Operation::Status,
        );

        assert_eq!(error.code, "printerTimeout");
        assert_eq!(error.operation, Some("status"));
    }

    #[test]
    fn a_refused_live_view_tells_the_user_which_printer_setting_to_enable() {
        for refusal in [
            melt_core::bambu::CameraError::LiveViewDisabled,
            melt_core::bambu::CameraError::LiveViewRejected,
        ] {
            let error = operation_error(
                drivers::DriverError::Camera(refusal),
                Operation::CameraStream,
            );

            assert_eq!(error.code, "cameraPreviewUnavailable");
            assert!(error.detail.unwrap().contains("LAN Only Liveview"));
        }
    }

    #[test]
    fn moonraker_refusals_carry_the_printer_reason_as_detail() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            let body = r#"{"error":{"code":400,"message":"Must home axis first"}}"#;
            write!(
                stream,
                "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let profile = moonraker::Profile::new(&host, false, Duration::from_secs(5)).unwrap();
        let refused = moonraker::Client::new(profile)
            .unwrap()
            .emergency_stop(None)
            .unwrap_err();
        server.join().unwrap();

        let error = operation_error(
            drivers::DriverError::Moonraker(refused),
            Operation::EmergencyStop,
        );

        assert_eq!(error.code, "printerOperationFailed");
        assert_eq!(error.detail.as_deref(), Some("Must home axis first"));
    }

    /// The settings panel shows the model rather than accepting one, so a
    /// hand-added printer that was never discovered has to get its model from
    /// the serial. Without this, its public-catalogue lookup stays disabled.
    #[test]
    fn an_undiscovered_printer_still_resolves_a_model_for_the_catalogue() {
        let presence = PresenceState {
            cache: Arc::new(Mutex::new(PresenceCache::default())),
            scan_lock: Arc::new(Mutex::new(())),
        };
        let profile = Profile {
            driver: "bambu-lan".into(),
            host: "192.0.2.10".into(),
            serial: "01P00000000000".into(),
            model: String::new(),
            timeout: "10s".into(),
            insecure: false,
            created: String::new(),
            updated: String::new(),
        };

        let resolved = profile_with_observed_model(profile.clone(), &presence);
        assert_eq!(resolved.model, "Bambu Lab P1S");

        // A model already on the profile is never overwritten.
        let configured = Profile {
            model: "H2D".into(),
            ..profile
        };
        assert_eq!(
            profile_with_observed_model(configured, &presence).model,
            "H2D"
        );
    }

    #[test]
    fn unsigned_commands_report_a_signing_requirement_not_bad_credentials() {
        let error = operation_error(
            drivers::DriverError::Bambu(melt_core::bambu::TransportError::UnsignedCommand),
            Operation::JobStart,
        );

        assert_eq!(error.code, "printerSigningRequired");
    }

    #[test]
    fn status_cache_round_trips_the_last_monitoring_payload() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_status_cache_from(dir.path()).is_none());

        let entries = vec![MonitorEntry {
            name: "attic-p1s".into(),
            driver: "bambu-lan".into(),
            status: None,
            error: None,
            stale: false,
            connection_state: MonitorConnectionState::Connecting,
            observed_at: None,
        }];
        save_status_cache_to(dir.path(), &entries);

        let cached = load_status_cache_from(dir.path()).unwrap();
        assert_eq!(cached, serde_json::to_value(&entries).unwrap());
    }

    #[test]
    fn status_cache_skips_writes_that_only_refresh_observed_at() {
        let entry = |observed_at: &str, stale: bool| MonitorEntry {
            name: "attic-p1s".into(),
            driver: "bambu-lan".into(),
            status: None,
            error: None,
            stale,
            connection_state: MonitorConnectionState::Live,
            observed_at: Some(observed_at.into()),
        };
        let start = Instant::now();
        let mut throttle = StatusCacheThrottle::default();

        assert!(throttle.should_save(&[entry("t0", false)], start));
        assert!(!throttle.should_save(&[entry("t1", false)], start + Duration::from_secs(5)));
        assert!(throttle.should_save(&[entry("t2", true)], start + Duration::from_secs(10)));
        assert!(!throttle.should_save(&[entry("t3", true)], start + Duration::from_secs(15)));
        assert!(throttle.should_save(
            &[entry("t4", true)],
            start + Duration::from_secs(10) + STATUS_CACHE_HEARTBEAT,
        ));
    }

    #[test]
    fn drying_notifications_require_a_finished_cycle() {
        use moonraker::DryingStatus::*;
        let sample = |status, minutes_remaining| moonraker::AmsDrying {
            status,
            minutes_remaining,
            active: status != Off,
            controllable: true,
            setting: None,
            blocked_reasons: vec![],
        };
        let off = sample(Off, None);
        assert!(super::drying_finished(&sample(Cooling, None), &off));
        assert!(super::drying_finished(&sample(Drying, Some(1)), &off));
        for phase in [
            Off,
            Checking,
            Stopping,
            Error,
            HeatOutOfControl,
            Unknown,
            Drying,
        ] {
            assert!(!super::drying_finished(&sample(phase, Some(30)), &off));
        }
        assert!(!super::drying_finished(
            &sample(Drying, Some(1)),
            &sample(Cooling, None)
        ));
        assert!(!super::drying_finished(
            &sample(Cooling, None),
            &sample(Off, Some(120))
        ));
    }

    #[test]
    fn a_network_restart_clears_the_pool_before_the_new_session_starts() {
        let lifecycle = crate::lifecycle::Lifecycle::waiting();
        let state = MonitorState::default();
        let idle = state.pool.lifecycle_generation();
        assert!(super::restart_monitoring(&lifecycle, &state).is_none());
        assert_eq!(
            state.pool.lifecycle_generation(),
            idle,
            "no session, nothing to restart"
        );

        lifecycle.update(Some(true), Some(crate::lifecycle::Permission::Granted));
        let old = lifecycle.session().unwrap();
        assert!(super::restart_monitoring(&lifecycle, &state).is_some());
        let new = lifecycle.session().unwrap();
        assert_ne!(new, old);
        // Work the new session admits now is never discarded by a late clear.
        let admitted = state.pool.lifecycle_generation();
        assert!(!state.pool.cleared_since(admitted));
        assert_ne!(admitted, idle);
    }

    #[test]
    fn a_command_ended_by_a_suspend_reports_the_network_not_the_profile() {
        let printer = DesktopPrinter {
            name: "printer".into(),
            driver: drivers::Profile::Moonraker(
                moonraker::Profile::new("http://127.0.0.1:1", false, Duration::from_millis(200))
                    .unwrap(),
            ),
            access_code: None,
            tls_fingerprint: None,
        };
        let state = MonitorState::default();
        let admitted = state.pool.lifecycle_generation();
        state.pool.remove("printer");
        let edited = super::ensure_state(
            &state,
            admitted,
            &printer,
            &super::READY_FOR_WORK,
            Operation::JobStart,
        );
        assert_eq!(edited.unwrap_err().code, "profileNotFound");

        let admitted = state.pool.lifecycle_generation();
        state.pool.clear();
        let suspended = super::ensure_state(
            &state,
            admitted,
            &printer,
            &super::READY_FOR_WORK,
            Operation::JobStart,
        );
        assert_eq!(suspended.unwrap_err().code, "networkUnavailable");
        let started =
            super::current_pool_operation(&state, admitted, Operation::JobStart, |_| Ok(()));
        assert_eq!(started.unwrap_err().code, "networkUnavailable");
    }

    #[test]
    fn a_firmware_check_admitted_before_a_suspend_never_connects() {
        let pool = melt_core::pool::ConnectionPool::default();
        let admitted = pool.lifecycle_generation();
        pool.clear(); // suspended while credentials were being read
        let driver = drivers::Profile::Moonraker(
            moonraker::Profile::new("http://127.0.0.1:1", false, Duration::from_millis(200))
                .unwrap(),
        );
        // `None`: refused before connecting, not a failed connection attempt.
        assert!(
            super::firmware_report_if_current(
                &pool, admitted, "printer", &driver, None, None, false, false
            )
            .is_none()
        );
    }

    #[test]
    fn a_busy_printer_never_receives_the_print_file() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                seen.lock().unwrap().push(first.trim().to_owned());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let body = r#"{"result":{"status":{"webhooks":{"state":"ready"},"print_stats":{"state":"printing"}}}}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let printer = DesktopPrinter {
            name: "printer".into(),
            driver: drivers::Profile::Moonraker(
                moonraker::Profile::new(
                    &format!("http://{address}"),
                    false,
                    Duration::from_secs(2),
                )
                .unwrap(),
            ),
            access_code: None,
            tls_fingerprint: None,
        };
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), b"G28\n").unwrap();
        let state = MonitorState::default();
        let generation = state.pool.lifecycle_generation();

        let result = super::upload_print_file(
            &state,
            generation,
            &printer,
            source.path(),
            "/cube.gcode",
            true,
        );

        assert_eq!(result.unwrap_err().code, "printerWrongState");
        let requests = requests.lock().unwrap();
        assert!(!requests.is_empty(), "the printer was asked for its state");
        assert!(
            requests.iter().all(|request| !request.starts_with("POST")),
            "{requests:?}"
        );
    }

    #[test]
    fn only_a_completed_job_announces_completion() {
        let bodies = [
            r#"{"result":{"status":{"print_stats":{"state":"printing"}}}}"#,
            r#"{"result":{"status":{"print_stats":{"state":"complete"}}}}"#,
            r#"{"result":{"status":{"print_stats":{"state":"cancelled"}}}}"#,
            r#"{"result":{"status":{"webhooks":{"state":"ready"},"print_stats":{"state":"error"}}}}"#,
        ];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for body in bodies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let profile = drivers::Profile::Moonraker(
            moonraker::Profile::new(&format!("http://{address}"), false, Duration::from_secs(2))
                .unwrap(),
        );
        let [printing, completed, cancelled, failed] = bodies.map(|_| MonitorEntry {
            name: "printer".into(),
            driver: "moonraker".into(),
            status: Some(drivers::status(&profile, None, None).unwrap()),
            error: None,
            stale: false,
            connection_state: MonitorConnectionState::Live,
            observed_at: None,
        });
        server.join().unwrap();
        let preferences = super::NotificationPreferences::default();

        assert_eq!(
            super::notification_kind(&preferences, &printing, &completed),
            Some("completion")
        );
        assert_eq!(
            super::notification_kind(&preferences, &printing, &cancelled),
            None
        );
        assert_eq!(
            super::notification_kind(&preferences, &printing, &failed),
            Some("failure")
        );
        // A failure whose error arrives one report late passes through an idle
        // sample first. That sample announces nothing and the error still does.
        assert_eq!(
            super::notification_kind(&preferences, &cancelled, &failed),
            Some("failure")
        );
    }

    #[test]
    fn monitor_lifecycle_expires_recovery_and_initial_synchronization() {
        let started = Instant::now();
        let recent = started + Duration::from_secs(20);
        let expired = started + Duration::from_secs(31);

        assert_eq!(
            monitor_connection_state(recent, started, Some(started), true),
            MonitorConnectionState::Recovering
        );
        assert_eq!(
            monitor_connection_state(expired, started, Some(started), true),
            MonitorConnectionState::Offline
        );
        assert_eq!(
            monitor_connection_state(recent, started, None, true),
            MonitorConnectionState::Synchronizing
        );
        assert_eq!(
            monitor_connection_state(expired, started, None, true),
            MonitorConnectionState::Offline
        );
        assert_eq!(
            monitor_connection_state(expired, started, Some(started), false),
            MonitorConnectionState::Live
        );
    }

    #[test]
    fn cached_status_rejects_an_invalidated_generation() {
        let state = MonitorState::default();
        let generation = state.pool.lifecycle_generation();
        let now = Instant::now();
        state.entries.lock().unwrap().insert(
            "printer".into(),
            CachedMonitor {
                next_poll: now + Duration::from_secs(5),
                sampled_at: now,
                started_at: now,
                observed_at: None,
                backoff: melt_core::monitor::Backoff::new(Duration::from_secs(5)),
                invalidated: false,
                entry: MonitorEntry {
                    name: "printer".into(),
                    driver: "moonraker".into(),
                    status: None,
                    error: None,
                    stale: false,
                    connection_state: MonitorConnectionState::Connecting,
                    observed_at: None,
                },
            },
        );

        state.pool.remove("printer");

        assert!(cached_ui_monitor_entry(&state, "printer", generation).is_none());
        assert!(state.entries.lock().unwrap().contains_key("printer"));
    }

    #[test]
    fn blocked_network_refuses_printer_commands_but_keeps_local_ones() {
        use crate::lifecycle::{Access, Permission};
        let blocked = Access {
            foreground: true,
            permission: Permission::Denied,
            active: false,
        };
        let active = Access {
            active: true,
            permission: Permission::Granted,
            ..blocked
        };
        for (command, offline) in [
            ("configured_printers", true),
            ("remove_configured_printer", true),
            ("request_network_access", true),
            ("leave_app", true),
            ("notification_access", true),
            ("request_notification_access", true),
            ("printer_capabilities", false),
            ("printer_light_set", false),
            ("create_configured_printer", false),
            ("discover_printers", false),
            ("some_future_command", false),
        ] {
            assert_eq!(
                super::allowed_now(command, blocked, false),
                offline,
                "{command}"
            );
            assert!(super::allowed_now(command, active, false), "{command}");
        }
    }

    #[test]
    fn android_refuses_unqualified_commands_even_with_network_access() {
        let active = crate::lifecycle::Access {
            foreground: true,
            permission: crate::lifecycle::Permission::Granted,
            active: true,
        };
        for (command, qualified) in [
            ("printer_status", true),
            ("printer_light_set", true),
            ("leave_app", true),
            ("create_configured_printer", true),
            ("configured_printers", true),
            ("discover_printers", true),
            ("printer_firmware_updates", true),
            ("printer_file_upload", true),
            ("cached_firmware_updates", true),
            ("printer_public_firmware_catalogue", true),
            ("update_firmware_catalogue_preferences", true),
            ("camera_h264_stream", true),
            ("camera_mjpeg_stream", true),
            ("camera_snapshot", true),
            ("camera_webrtc_offer", true),
            ("plug_set_power", true),
            ("plug_status", true),
            ("plug_add", true),
            ("notification_access", true),
            ("request_notification_access", true),
            ("some_future_command", false),
        ] {
            assert_eq!(
                super::allowed_now(command, active, true),
                qualified,
                "{command}"
            );
        }
    }

    #[test]
    fn a_transfer_cannot_be_canceled_once_its_export_starts_and_leaves_no_record() {
        let state = super::TransferState::default();
        state.start("a");
        assert!(state.commit("a"), "nothing canceled it");
        assert_eq!(state.cancel("a").unwrap_err().code, "transferFinishing");
        state.finish("a");

        state.start("b");
        state.cancel("b").unwrap();
        assert!(state.is_canceled("b"));
        assert!(!state.commit("b"), "canceled during the integrity checks");
        state.finish("b");

        assert!(state.transfers.lock().unwrap().is_empty());
    }

    #[test]
    fn canceled_transfers_stop_copying() {
        struct Canceled;
        impl std::io::Write for Canceled {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(super::transfer_canceled())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(std::io::copy(&mut &b"data"[..], &mut Canceled).is_err());
        });
        // io::copy retries some errors forever; a cancel must not be one of them.
        assert_eq!(
            receiver.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(true)
        );
    }

    #[test]
    fn features_follow_the_android_allowlist() {
        assert_eq!(
            serde_json::to_value(super::app_info()).unwrap()["platform"],
            "desktop"
        );
        let desktop = serde_json::to_value(super::features(false)).unwrap();
        let android = serde_json::to_value(super::features(true)).unwrap();
        for feature in [
            "discovery",
            "cameras",
            "plugs",
            "files",
            "firmware",
            "slicers",
            "systemNotifications",
            "libraryFolder",
        ] {
            assert_eq!(desktop[feature], true, "{feature}");
            // Phase 4 qualifies files; phase 5 cameras, notifications, and plugs.
            assert_eq!(
                android[feature],
                matches!(
                    feature,
                    "files"
                        | "cameras"
                        | "systemNotifications"
                        | "plugs"
                        | "discovery"
                        | "firmware"
                ),
                "{feature}"
            );
        }
        let active = crate::lifecycle::Access {
            foreground: true,
            permission: crate::lifecycle::Permission::Granted,
            active: true,
        };
        // Slicers are desktop applications.
        for command in ["detect_slicers", "open_file_with_slicer"] {
            assert!(!super::allowed_now(command, active, true), "{command}");
        }
    }

    #[test]
    fn every_android_command_is_a_real_command() {
        let source = [include_str!("app.rs"), include_str!("plugs.rs")].concat();
        for command in super::MOBILE_COMMANDS {
            assert!(source.contains(&format!("fn {command}(")), "{command}");
        }
    }

    #[test]
    fn an_existing_printer_file_has_its_own_code_so_the_interface_can_offer_to_replace_it() {
        for error in [
            drivers::DriverError::Moonraker(moonraker::Error::FileAlreadyExists),
            drivers::DriverError::Bambu(melt_core::bambu::TransportError::FileAlreadyExists),
        ] {
            assert_eq!(
                super::operation_error(error, Operation::FileUpload).code,
                "printerFileExists"
            );
        }
    }

    #[test]
    fn an_unreadable_moonraker_key_fails_on_android_but_not_without_a_desktop_keyring() {
        use melt_core::keychain::{SecretError, SecretStore};
        struct Unreadable;
        impl SecretStore for Unreadable {
            fn get(&self, _: &str, _: &str) -> Result<String, SecretError> {
                Err(SecretError::Unavailable("keystore".into()))
            }
            fn set(&self, _: &str, _: &str, _: &str) -> Result<(), SecretError> {
                unreachable!()
            }
            fn delete(&self, _: &str, _: &str) -> Result<(), SecretError> {
                unreachable!()
            }
        }
        let moonraker = drivers::Driver::Moonraker;
        // Desktop: keyless trusted-LAN Moonraker works with no keyring at all.
        assert_eq!(
            super::access_code_in(&Unreadable, false, "moonraker", "klipper", moonraker).unwrap(),
            None
        );
        // Android's sealed store always exists: a failure is a real failure,
        // not a keyless profile.
        assert_eq!(
            super::access_code_in(&Unreadable, true, "moonraker", "klipper", moonraker)
                .unwrap_err()
                .code,
            "keychainFailed"
        );
    }

    #[test]
    fn readings_from_before_a_suspend_never_authorize_a_command() {
        let state = MonitorState::default();
        let now = Instant::now();
        let idle = moonraker::Status {
            state: moonraker::PrinterState::Idle,
            job_completed: false,
            temperatures: None,
            job: None,
            progress: None,
            errors: Vec::new(),
            warnings: Vec::new(),
            fans: Default::default(),
            time_estimates: None,
            speed_level: None,
            wifi: None,
            lights: Default::default(),
            controls: Default::default(),
            print_meta: None,
            stage: None,
            stage_code: None,
            timelapse: None,
            gcode_position: None,
            firmware_version: None,
            extensions: Default::default(),
        };
        state.entries.lock().unwrap().insert(
            "printer".into(),
            CachedMonitor {
                next_poll: now,
                sampled_at: now,
                started_at: now,
                observed_at: Some(now),
                backoff: melt_core::monitor::Backoff::new(Duration::from_secs(5)),
                invalidated: false,
                entry: MonitorEntry {
                    name: "printer".into(),
                    driver: "moonraker".into(),
                    status: Some(idle),
                    error: None,
                    stale: false,
                    connection_state: MonitorConnectionState::Live,
                    observed_at: None,
                },
            },
        );
        suspend_monitoring(&state);
        // Nothing listens here: only the stale cache could say "idle".
        let printer = DesktopPrinter {
            name: "printer".into(),
            driver: drivers::Profile::Moonraker(
                moonraker::Profile::new("http://127.0.0.1:1", false, Duration::from_millis(200))
                    .unwrap(),
            ),
            access_code: None,
            tls_fingerprint: None,
        };
        let generation = state.pool.lifecycle_generation();
        assert!(
            ensure_state(
                &state,
                generation,
                &printer,
                &[moonraker::PrinterState::Idle],
                Operation::JobStart,
            )
            .is_err()
        );
    }

    #[test]
    fn suspending_keeps_readings_as_stale_and_forces_a_fresh_poll() {
        let state = MonitorState::default();
        let generation = state.pool.lifecycle_generation();
        let now = Instant::now();
        state.entries.lock().unwrap().insert(
            "printer".into(),
            CachedMonitor {
                next_poll: now + Duration::from_secs(60),
                sampled_at: now,
                started_at: now,
                observed_at: Some(now),
                backoff: melt_core::monitor::Backoff::new(Duration::from_secs(5)),
                invalidated: false,
                entry: MonitorEntry {
                    name: "printer".into(),
                    driver: "moonraker".into(),
                    status: None,
                    error: None,
                    stale: false,
                    connection_state: MonitorConnectionState::Live,
                    observed_at: Some("2026-12-30T12:00:00Z".into()),
                },
            },
        );

        let snapshot = suspend_monitoring(&state);

        assert!(!state.pool.is_current_generation(generation));
        let current = state.pool.lifecycle_generation();
        assert!(cached_ui_monitor_entry(&state, "printer", current).is_none());
        let entries = state.entries.lock().unwrap();
        let cached = &entries["printer"];
        assert!(cached.invalidated && cached.entry.stale);
        assert!(cached.next_poll <= Instant::now());
        assert_eq!(
            cached.entry.connection_state,
            MonitorConnectionState::Recovering
        );
        assert_eq!(
            cached.entry.observed_at.as_deref(),
            Some("2026-12-30T12:00:00Z")
        );
        assert!(snapshot == vec![cached.entry.clone()]);
    }

    #[test]
    fn persisted_readings_replay_as_stale_until_a_new_observation() {
        let cached = serde_json::json!([
            {"name": "a", "status": {"state": "idle"}, "stale": false, "connectionState": "live"},
            {"name": "b", "stale": true, "connectionState": "offline"}
        ]);
        assert_eq!(
            stale_snapshot(cached),
            serde_json::json!([
                {"name": "a", "status": {"state": "idle"}, "stale": true, "connectionState": "recovering"},
                {"name": "b", "stale": true, "connectionState": "offline"}
            ])
        );
    }

    #[test]
    fn removed_printer_discards_an_in_flight_monitor_result() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (request_tx, request_rx) = mpsc::channel();
        let (respond_tx, respond_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            request_tx.send(()).unwrap();
            respond_rx.recv().unwrap();
            let body = r#"{"result":{"status":{"print_stats":{"state":"standby"}}}}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let state = MonitorState::default();
        let generation = state.pool.lifecycle_generation();
        let profile = Profile {
            driver: "moonraker".into(),
            host: format!("http://{address}"),
            serial: String::new(),
            model: String::new(),
            timeout: "2s".into(),
            insecure: false,
            created: String::new(),
            updated: String::new(),
        };
        let monitor_state = state.clone();
        let monitor = thread::spawn(move || {
            cached_monitor_entry_at(&monitor_state, "printer".into(), profile, generation)
        });
        request_rx.recv().unwrap();

        state.pool.remove("printer");
        respond_tx.send(()).unwrap();

        assert!(monitor.join().unwrap().is_none());
        server.join().unwrap();
        assert!(state.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn failed_refresh_retains_the_last_successful_status_as_stale() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            let body = r#"{"result":{"status":{"print_stats":{"state":"printing"}}}}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();

            // Accept the refresh and close without a response to simulate a
            // transient disconnect after a known printing state.
            let _ = listener.accept().unwrap();
        });
        let state = MonitorState::default();
        let generation = state.pool.lifecycle_generation();
        let profile = Profile {
            driver: "moonraker".into(),
            host: format!("http://{address}"),
            serial: String::new(),
            model: String::new(),
            timeout: "250ms".into(),
            insecure: false,
            created: String::new(),
            updated: String::new(),
        };

        let first =
            cached_monitor_entry_at(&state, "printer".into(), profile.clone(), generation).unwrap();
        assert_eq!(
            first.status.as_ref().map(|status| status.state),
            Some(moonraker::PrinterState::Printing)
        );
        assert!(!first.stale);
        let observed_at = first.observed_at.clone();
        state
            .entries
            .lock()
            .unwrap()
            .get_mut("printer")
            .unwrap()
            .next_poll = Instant::now();

        let failed =
            cached_monitor_entry_at(&state, "printer".into(), profile, generation).unwrap();
        server.join().unwrap();

        assert_eq!(
            failed.status.as_ref().map(|status| status.state),
            Some(moonraker::PrinterState::Printing)
        );
        assert!(failed.error.is_some());
        assert!(failed.stale);
        assert_eq!(failed.observed_at, observed_at);
    }

    #[test]
    fn stale_command_state_checks_reuse_the_pooled_client() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            for body in [
                r#"{"result":{"status":{"print_stats":{"state":"standby"}}}}"#,
                r#"{"result":{}}"#,
            ] {
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                stream.flush().unwrap();
            }
        });
        let profile =
            moonraker::Profile::new(&format!("http://{address}"), false, Duration::from_secs(2))
                .unwrap();
        let printer = DesktopPrinter {
            name: "printer".into(),
            driver: drivers::Profile::Moonraker(profile),
            access_code: None,
            tls_fingerprint: None,
        };
        let state = MonitorState::default();

        ensure_state(
            &state,
            state.pool.lifecycle_generation(),
            &printer,
            &[moonraker::PrinterState::Idle],
            Operation::EmergencyStop,
        )
        .unwrap();
        state
            .pool
            .emergency_stop(
                &printer.name,
                &printer.driver,
                printer.access_code.as_deref(),
                printer.tls_fingerprint.as_deref(),
            )
            .unwrap();

        server.join().unwrap();
    }

    #[test]
    fn a_failed_job_keeps_the_printer_ready_for_new_work() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            for body in [
                r#"{"result":{"status":{"webhooks":{"state":"ready"},"print_stats":{"state":"error","message":"Move out of range"}}}}"#,
                r#"{"result":{"status":{"webhooks":{"state":"ready"},"print_stats":{"state":"paused"}}}}"#,
            ] {
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                stream.flush().unwrap();
            }
        });
        let profile =
            moonraker::Profile::new(&format!("http://{address}"), false, Duration::from_secs(2))
                .unwrap();
        let printer = DesktopPrinter {
            name: "printer".into(),
            driver: drivers::Profile::Moonraker(profile),
            access_code: None,
            tls_fingerprint: None,
        };
        let state = MonitorState::default();
        let generation = state.pool.lifecycle_generation();

        ensure_state(
            &state,
            generation,
            &printer,
            &super::READY_FOR_WORK,
            Operation::JobStart,
        )
        .unwrap();
        let busy = ensure_state(
            &state,
            generation,
            &printer,
            &super::READY_FOR_WORK,
            Operation::JobStart,
        )
        .unwrap_err();

        server.join().unwrap();
        assert_eq!(busy.code, "printerWrongState");
        assert_eq!(busy.state, Some("paused"));
        for blocked in [
            moonraker::PrinterState::Printing,
            moonraker::PrinterState::Unknown,
        ] {
            assert!(
                super::check_allowed_state(blocked, &super::READY_FOR_WORK, Operation::MotionHome)
                    .is_err()
            );
        }
    }

    fn zip_with_entries(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buffer = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buffer));
            let options = zip::write::SimpleFileOptions::default();
            for (name, contents) in entries {
                zip.start_file(*name, options).unwrap();
                std::io::Write::write_all(&mut zip, contents).unwrap();
            }
            zip.finish().unwrap();
        }
        buffer
    }

    fn test_png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![0; (width * height * 3) as usize])
            .unwrap();
        drop(writer);
        bytes
    }

    #[test]
    fn prefers_a_thumbnail_named_png_over_others() {
        let icon = test_png(1, 1);
        let plate = test_png(2, 1);
        let thumb = test_png(3, 1);
        let bytes = zip_with_entries(&[
            ("preview/icon.png", &icon),
            ("Metadata/PLATE_1.png", &plate),
            ("Metadata/thumbnail_middle.png", &thumb),
        ]);
        let thumbnail = extract_3mf_thumbnail(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(thumbnail, thumb);
    }

    /// Real slicers don't all name their preview the same way, so anything
    /// exact-path matching would miss files a "thumbnail"-named search
    /// still finds; falling back to the first PNG covers those too.
    #[test]
    fn falls_back_to_the_first_png_when_none_are_named_thumbnail() {
        let icon = test_png(1, 1);
        let other = test_png(2, 1);
        let bytes = zip_with_entries(&[
            ("3D/3dmodel.model", b"<model/>"),
            ("preview/icon.png", &icon),
            ("preview/other.png", &other),
        ]);
        let thumbnail = extract_3mf_thumbnail(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(thumbnail, icon);
    }

    #[test]
    fn finds_no_thumbnail_when_the_bundle_has_no_png() {
        let bytes = zip_with_entries(&[("3D/3dmodel.model", b"<model/>")]);
        assert!(extract_3mf_thumbnail(std::io::Cursor::new(bytes)).is_none());
    }

    #[test]
    fn camera_preview_accepts_only_the_issued_token() {
        assert!(camera_preview_request(
            format!("GET {TOKEN} HTTP/1.1\r\nHost: 127.0.0.1:4000\r\n\r\n").as_bytes(),
            TOKEN
        ));
        // A forged Host header is no longer enough on its own.
        assert!(!camera_preview_request(
            b"GET /stream HTTP/1.1\r\nHost: 127.0.0.1:4000\r\n\r\n",
            TOKEN
        ));
        assert!(!camera_preview_request(
            b"GET /stream/0123456789abcdef0123456789abcdee HTTP/1.1\r\nHost: localhost\r\n\r\n",
            TOKEN
        ));
        assert!(!camera_preview_request(
            format!("GET {TOKEN}/../ HTTP/1.1\r\n\r\n").as_bytes(),
            TOKEN
        ));
        assert!(!camera_preview_request(b"", TOKEN));
    }

    #[test]
    fn camera_viewer_request_waits_on_a_socket_that_inherited_non_blocking_mode() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut socket, _) = listener.accept().unwrap();
        // macOS and Windows hand back accepted sockets in the listener's
        // non-blocking mode; Linux does not, so reproduce it explicitly.
        socket.set_nonblocking(true).unwrap();
        let request = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            client
                .write_all(format!("GET {TOKEN} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
                .unwrap();
            client
        });

        assert!(camera_viewer_authorized(&mut socket, TOKEN));
        drop(request.join().unwrap());
    }

    #[test]
    fn stopping_one_viewer_leaves_the_others() {
        let viewers = CameraViewers::default();
        let (a, b) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let first = viewers.insert(Viewer::Proxy(Arc::clone(&a))).unwrap();
        let second = viewers.insert(Viewer::Proxy(Arc::clone(&b))).unwrap();
        assert_ne!(first, second);
        assert_eq!(first.len(), 32);
        viewers.stop(Some(&first));
        assert!(a.load(Ordering::Acquire));
        assert!(!b.load(Ordering::Acquire));
        viewers.stop(Some(&first));
        viewers.stop(None);
        assert!(b.load(Ordering::Acquire));
        assert!(viewers.lock().is_empty());
    }

    #[test]
    fn camera_errors_map_to_stable_codes() {
        let cases = [
            (CameraError::MissingName, "profileMissingName"),
            (CameraError::InvalidName, "profileInvalidName"),
            (CameraError::InvalidHost, "profileInvalidHost"),
            (CameraError::UnknownDriver("x".into()), "profileInvalid"),
            (CameraError::InvalidQuality, "profileInvalid"),
            (CameraError::InvalidUsername, "cameraInvalidUsername"),
            (CameraError::InvalidPassword, "cameraInvalidPassword"),
            (CameraError::InvalidPort, "cameraInvalidPort"),
            (CameraError::InvalidTimeout, "cameraInvalidTimeout"),
            (CameraError::NotFound("c".into()), "cameraNotFound"),
            (CameraError::AlreadyExists("c".into()), "cameraExists"),
            (CameraError::PrinterNotFound("p".into()), "profileNotFound"),
            (
                CameraError::NotLinked {
                    printer: "p".into(),
                    camera: "c".into(),
                },
                "cameraNotLinked",
            ),
            (CameraError::Authentication, "cameraAuthFailed"),
            (CameraError::DigestRequired, "cameraDigestRequired"),
            (
                CameraError::Connect(std::io::ErrorKind::ConnectionRefused.into()),
                "cameraUnreachable",
            ),
            (CameraError::Stream("busy".into()), "cameraUnreachable"),
            (CameraError::Timeout, "cameraTimeout"),
            (CameraError::UnsupportedCodec, "cameraUnsupportedCodec"),
            (CameraError::MissingSecret, "cameraPasswordUnavailable"),
            (CameraError::RollbackFailed, "keychainFailed"),
        ];
        for (error, code) in cases {
            assert_eq!(camera_error(error).code, code);
        }
        assert_eq!(
            camera_error(CameraError::Stream("RTSP DESCRIBE failed".into())).detail,
            Some("camera stream failed: RTSP DESCRIBE failed".into())
        );
    }

    #[test]
    fn h264_codec_comes_from_the_sps_profile_and_level() {
        assert_eq!(
            h264_codec(&[0x67, 0x64, 0x0c, 0x1f]),
            Some("avc1.640c1f".to_owned())
        );
        // Tapo C510W stream1 (fixtures/tapo): Main profile, level 5.2.
        assert_eq!(
            h264_codec(&[0x27, 0x4d, 0x00, 0x34]),
            Some("avc1.4d0034".to_owned())
        );
        assert_eq!(h264_codec(&[0x68, 0x64, 0x0c, 0x1f]), None);
        assert_eq!(h264_codec(&[0x67, 0x64]), None);
    }

    #[test]
    fn h264_frame_header_is_network_ordered() {
        assert_eq!(
            h264_frame_header(0x01020304, 0x0102030405060708, true),
            [1, 2, 3, 4, 1, 2, 3, 4, 5, 6, 7, 8, 1]
        );
    }
}
