use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

#[test]
fn package_configuration_keeps_the_native_artifact_and_cli_contracts() {
    let config: Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("valid Tauri config");

    assert_eq!(config["productName"], "Melt");
    assert_eq!(config["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(config["identifier"], "app.polimero.melt");
    assert_eq!(config["bundle"]["active"], true);
    assert_eq!(config["bundle"]["targets"], "all");
    assert_eq!(env!("CARGO_PKG_LICENSE"), "AGPL-3.0-only");
    assert_eq!(
        config["bundle"]["resources"],
        serde_json::json!([
            "../../LICENSE",
            "../../THIRD_PARTY_NOTICES.md",
            "../../LICENSES/model-thumbs-MIT.txt"
        ])
    );
    for resource in config["bundle"]["resources"].as_array().unwrap() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(resource.as_str().unwrap());
        assert!(
            path.is_file(),
            "missing license resource: {}",
            path.display()
        );
    }

    assert_eq!(config["app"]["windows"][0]["minWidth"], 1280);
    assert_eq!(config["app"]["windows"][0]["minHeight"], 800);
    assert_eq!(config["app"]["windows"][0]["maximized"], true);

    // A declared but missing icon only fails on the macOS/Windows release
    // runners, so resolve every path here instead. Order matters: Tauri embeds
    // the first PNG as the default window icon, so 32x32 must not lead.
    let icons = config["bundle"]["icon"]
        .as_array()
        .expect("declared bundle icons");
    assert_eq!(
        config["bundle"]["icon"],
        serde_json::json!([
            "icons/128x128.png",
            "icons/128x128@2x.png",
            "icons/32x32.png",
            "icons/icon.icns",
            "icons/icon.ico"
        ])
    );
    for icon in icons {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(icon.as_str().expect("icon path"));
        assert!(path.is_file(), "missing bundle icon: {}", path.display());
    }

    let output = Command::new(env!("CARGO_BIN_EXE_melt"))
        .args(["version", "--output", "json"])
        .output()
        .expect("run packaged CLI entry point");
    assert!(output.status.success());
    let envelope: Value = serde_json::from_slice(&output.stdout).expect("JSON version envelope");
    assert_eq!(envelope["ok"], true);
    assert_eq!(envelope["meta"]["command"], "version");
    assert_eq!(
        envelope["data"]["modes"],
        serde_json::json!(["gui", "headless"])
    );
}

#[test]
fn cli_requires_yes_when_stdin_is_not_a_terminal() {
    let config = tempfile::tempdir().unwrap();
    for args in [
        ["printer", "remove", "garage"].as_slice(),
        &["printer", "tls", "refresh", "garage"],
        &["files", "delete", "garage", "gcodes:/cube.gcode"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_melt"))
            .args(args)
            .args(["--output", "json"])
            .env("MELT_CONFIG_DIR", config.path())
            .stdin(Stdio::null())
            .output()
            .expect("run packaged CLI entry point");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let envelope: Value = serde_json::from_slice(&output.stdout).expect("JSON error envelope");
        assert_eq!(
            envelope["error"]["message"], "non-interactive mode requires --yes",
            "{args:?}"
        );
    }
}

#[test]
fn android_window_drops_desktop_size_constraints_but_keeps_the_main_label() {
    let config: Value = serde_json::from_str(include_str!("../tauri.android.conf.json"))
        .expect("valid Android Tauri config");

    // Tauri merges platform files over tauri.conf.json, so anything absent here
    // (identifier, frontendDist, bundle) is inherited from the desktop config.
    let windows = config["app"]["windows"]
        .as_array()
        .expect("window override");
    assert_eq!(windows.len(), 1);
    let window = windows[0].as_object().unwrap();
    // Capabilities grant permissions to the "main" label, the default.
    assert_eq!(
        window
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or("main"),
        "main"
    );
    for key in ["width", "height", "minWidth", "minHeight", "maximized"] {
        assert!(!window.contains_key(key), "Android window sets {key}");
    }
}
