//! JNI entry points `MainActivity` calls. Each one runs on the Android main thread.

use jni::{
    EnvUnowned, JavaVM,
    errors::ThrowRuntimeExAndDefault,
    jni_mangle, jni_sig, jni_str,
    objects::{Global, JByteArray, JClass, JObject, JValue},
};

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
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>();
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
