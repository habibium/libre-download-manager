//! What Android needs before the engine may run: certificates are checked by the
//! system, which is only reachable through Java.

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JObject};
use jni::{Env, EnvUnowned, JavaVM, errors, jni_mangle};

/// Call once with the application context before the first `Engine.open`.
#[jni_mangle("io.github.habibium.libredownloadmanager.NativeLibrary")]
pub fn init<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, context: JObject<'local>) {
    env.with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<ThrowRuntimeExAndDefault>();
}

/// Otherwise every event would attach its thread to the Java machine and detach it again.
pub(crate) fn attach_thread() {
    if let Ok(vm) = JavaVM::singleton() {
        let _ = vm.attach_current_thread(|_: &mut Env| Ok::<_, errors::Error>(()));
    }
}
