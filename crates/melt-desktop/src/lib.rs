//! The Melt app shared by the desktop launcher and the Android shared library.
//! `preview` stays public for the reproducible benchmark.
mod app;
pub mod preview;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    app::run();
}

/// Hands reqwest's platform verifier the JVM and application context so HTTPS
/// is checked by Android's trust manager. `MainActivity` calls this before
/// Tauri starts any worker; a client used before it panics on verification.
#[cfg(target_os = "android")]
#[jni::jni_mangle("app.polimero.melt.MainActivity")]
pub fn init_tls<'caller>(
    mut env: jni::EnvUnowned<'caller>,
    _class: jni::objects::JClass<'caller>,
    context: jni::objects::JObject<'caller>,
) {
    env.with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
