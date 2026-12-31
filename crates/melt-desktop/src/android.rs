//! JNI entry points `MainActivity` calls. Each one runs on the Android main thread.

use std::sync::OnceLock;

use jni::{
    EnvUnowned, JavaVM,
    errors::ThrowRuntimeExAndDefault,
    jni_mangle, jni_sig, jni_str,
    objects::{Global, JByteArray, JClass, JObject, JString, JValue},
    sys::{jboolean, jint},
};

use crate::{app, lifecycle::Permission};

/// `MainActivity`'s class, for calls back into it from Rust threads.
static ACTIVITY: OnceLock<(JavaVM, Global<JClass<'static>>)> = OnceLock::new();

/// Runs in `MainActivity.onCreate` before Tauri starts any worker. It gives
/// reqwest's platform verifier the application context so HTTPS is checked by
/// Android's trust manager, and installs the Keystore sealer for secrets.
#[jni_mangle("app.polimero.melt.MainActivity")]
pub fn init_native<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    context: JObject<'caller>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        rustls_platform_verifier::android::init_with_env(env, context)?;
        // Found here because only the main thread sees the app's class loader.
        let class = env.find_class(jni_str!("app/polimero/melt/SecretBox"))?;
        melt_core::keychain::set_sealer(Box::new(KeystoreSealer {
            vm: env.get_java_vm()?,
            class: env.new_global_ref(class)?,
        }));
        let activity = env.find_class(jni_str!("app/polimero/melt/MainActivity"))?;
        let _ = ACTIVITY.set((env.get_java_vm()?, env.new_global_ref(activity)?));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>();
}

/// Foreground state and local-network permission, reported on start, stop,
/// resume, and permission results. `permission` is 0 unknown, 1 granted,
/// 2 denied.
#[jni_mangle("app.polimero.melt.MainActivity")]
pub fn report_network_access<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    foreground: jboolean,
    permission: jint,
) {
    let permission = match permission {
        1 => Permission::Granted,
        2 => Permission::Denied,
        _ => Permission::Unknown,
    };
    app::report_network_access(Some(foreground), Some(permission));
}

/// The default network (re)connected, as after Wi-Fi recovery.
#[jni_mangle("app.polimero.melt.MainActivity")]
pub fn report_network_available<'caller>(_env: EnvUnowned<'caller>, _class: JClass<'caller>) {
    app::report_network_available();
}

/// Shows the permission prompt, or Melt's settings once Android stops showing it.
pub(crate) fn request_local_network() {
    call_activity(jni_str!("requestLocalNetwork"));
}

/// Moves Melt to the background, as Back does in other Android apps.
pub(crate) fn leave_app() {
    call_activity(jni_str!("leaveApp"));
}

/// Copies the picked document at `uri` into `path` and returns its display name.
pub(crate) fn import_document(uri: &str, path: &std::path::Path) -> Result<String, String> {
    call_documents(
        jni_str!("importDocument"),
        uri,
        &path.to_string_lossy(),
        true,
    )
    .map(Option::unwrap_or_default)
}

/// Writes the private file at `path` to the picked document at `uri`.
/// Copies `path` to the picked document at `uri`. Kotlin cleans up a failed
/// export itself; if it could not restore an existing document, that
/// document's previous contents are left in `backup`.
pub(crate) fn export_document(
    path: &std::path::Path,
    uri: &str,
    backup: &std::path::Path,
) -> Result<(), String> {
    if !crate::library::document_uri(uri) {
        return Err("not a picked document".into());
    }
    let (vm, class) = ACTIVITY.get().ok_or("Melt is not running")?;
    vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let path = env.new_string(path.to_string_lossy())?;
        let uri = env.new_string(uri)?;
        let backup = env.new_string(backup.to_string_lossy())?;
        let result = env.call_static_method(
            class,
            jni_str!("exportDocument"),
            jni_sig!((java.lang.String, java.lang.String, java.lang.String) -> void),
            &[
                JValue::from(&path),
                JValue::from(&uri),
                JValue::from(&backup),
            ],
        );
        // An IOException from the provider stays pending until cleared.
        if env.exception_check() {
            env.exception_clear();
        }
        result.map(|_| ())
    })
    .map_err(|error| error.to_string())
}

/// Deletes the picked document at `uri`, which the save dialog created empty.
pub(crate) fn discard_document(uri: &str) {
    if !crate::library::document_uri(uri) {
        return;
    }
    let Some((vm, class)) = ACTIVITY.get() else {
        return;
    };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let uri = env.new_string(uri)?;
        let result = env.call_static_method(
            class,
            jni_str!("discardDocument"),
            jni_sig!((java.lang.String) -> void),
            &[JValue::from(&uri)],
        );
        if env.exception_check() {
            env.exception_clear();
        }
        result.map(|_| ())
    });
}

fn call_documents(
    method: &'static jni::strings::JNIStr,
    first: &str,
    second: &str,
    returns_name: bool,
) -> Result<Option<String>, String> {
    let uri = if returns_name { first } else { second };
    if !crate::library::document_uri(uri) {
        return Err("not a picked document".into());
    }
    let (vm, class) = ACTIVITY.get().ok_or("Melt is not running")?;
    vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        let first = env.new_string(first)?;
        let second = env.new_string(second)?;
        let arguments = [JValue::from(&first), JValue::from(&second)];
        let result = if returns_name {
            env.call_static_method(
                class,
                method,
                jni_sig!((java.lang.String, java.lang.String) -> java.lang.String),
                &arguments,
            )
        } else {
            env.call_static_method(
                class,
                method,
                jni_sig!((java.lang.String, java.lang.String) -> void),
                &arguments,
            )
        };
        // An IOException from the provider stays pending until cleared.
        if env.exception_check() {
            env.exception_clear();
        }
        let result = result?;
        if !returns_name {
            return Ok(None);
        }
        let name = env.cast_local::<JString>(result.l()?)?;
        name.try_to_string(env).map(Some)
    })
    .map_err(|error| format!("document transfer failed: {error}"))
}

/// Opens Android's notification settings for Melt.
pub(crate) fn open_notification_settings() {
    call_activity(jni_str!("openNotificationSettings"));
}

/// Calls a no-argument static method of `MainActivity`.
fn call_activity(method: &'static jni::strings::JNIStr) {
    let Some((vm, class)) = ACTIVITY.get() else {
        return;
    };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let result = env.call_static_method(class, method, jni_sig!(() -> void), &[]);
        if env.exception_check() {
            env.exception_clear();
        }
        result.map(|_| ())
    });
}

/// AES-GCM through `SecretBox`, whose key never leaves Android Keystore.
struct KeystoreSealer {
    vm: JavaVM,
    class: Global<JClass<'static>>,
}

impl KeystoreSealer {
    fn call(
        &self,
        method: &'static jni::strings::JNIStr,
        aad: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, String> {
        self.vm
            .attach_current_thread(|env| -> jni::errors::Result<Vec<u8>> {
                let aad = env.byte_array_from_slice(aad)?;
                let input = env.byte_array_from_slice(input)?;
                let result = env.call_static_method(
                    &self.class,
                    method,
                    jni_sig!((byte[], byte[]) -> byte[]),
                    &[JValue::from(&aad), JValue::from(&input)],
                );
                // A Keystore exception stays pending until cleared.
                if env.exception_check() {
                    env.exception_clear();
                }
                let output = env.cast_local::<JByteArray>(result?.l()?)?;
                env.convert_byte_array(&output)
            })
            .map_err(|error| format!("Android Keystore: {error}"))
    }
}

impl melt_core::keychain::Sealer for KeystoreSealer {
    fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
        self.call(jni_str!("seal"), aad, plaintext)
    }

    fn open(&self, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, String> {
        self.call(jni_str!("open"), aad, sealed)
    }
}
