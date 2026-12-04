//! What TLS needs on Android before the first request.
//!
//! Elsewhere the bindings use the platform's own TLS library. Android has none
//! a native crate can link, so they use rustls there, which needs three things
//! no other platform does:
//!
//! - a crypto provider, installed once per process: ring, see
//!   [`install_crypto_provider`];
//! - for HTTPS, the system trust store, which only Java can read. reqwest asks
//!   `rustls-platform-verifier`, which calls `X509TrustManager` through JNI and
//!   so needs the `JavaVM` and an application `Context` first: [`JNI_OnLoad`];
//! - for the document channel's WebSocket, which `tokio-tungstenite` opens with
//!   `rustls-native-certs` rather than through reqwest, the directories the
//!   system keeps its CA certificates in: [`point_native_certs_at_system_store`].
//!
//! `System.loadLibrary("scribe_client_ffi")` calls [`JNI_OnLoad`]. The
//! generated Kotlin loads the library through JNA, which `dlopen`s it and does
//! *not*, so the app must call `System.loadLibrary` once, before its first
//! call into these bindings. JNA then finds the library already loaded.

use std::sync::Once;

use jni::{jni_sig, jni_str, sys::jint, JavaVM};

/// Where Android keeps the CA certificates it trusts, as PEM files named by
/// subject hash. Since Android 14 the live set is in the Conscrypt APEX, which
/// Google Play can update; `/system` keeps the set the device shipped with.
const CA_DIRECTORIES: [&str; 2] = [
    "/apex/com.android.conscrypt/cacerts",
    "/system/etc/security/cacerts",
];

/// # Safety
///
/// Called by the JVM's dynamic loader straight after
/// `System.loadLibrary("scribe_client_ffi")`, with the process's `JavaVM`.
/// Not meant to be called any other way.
#[no_mangle]
pub extern "system" fn JNI_OnLoad(
    raw_vm: *mut jni::sys::JavaVM,
    _reserved: *mut std::ffi::c_void,
) -> jint {
    install_crypto_provider();
    point_native_certs_at_system_store();
    init_platform_verifier(raw_vm);
    jni::sys::JNI_VERSION_1_6
}

/// ring, as the process-wide rustls provider. Idempotent, and called again
/// before every client is made, so a host that forgot `System.loadLibrary`
/// gets certificate errors it can diagnose rather than a panic inside rustls.
pub(crate) fn install_crypto_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Err only when a provider is already installed, which is fine.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Sets `SSL_CERT_DIR` to the system's CA directories, unless the host set it.
///
/// `rustls-native-certs` has no Android backend: on a Unix that is not macOS
/// it looks where OpenSSL installs on desktop Linux, finds nothing, and the
/// document channel fails with "no native root CA certificates found". It
/// reads this variable first.
fn point_native_certs_at_system_store() {
    if std::env::var_os("SSL_CERT_DIR").is_some() {
        return;
    }
    let present: Vec<&str> = CA_DIRECTORIES
        .into_iter()
        .filter(|dir| std::path::Path::new(dir).is_dir())
        .collect();
    if !present.is_empty() {
        // Before any thread of ours reads the environment: JNI_OnLoad runs
        // before the bindings' Tokio runtime exists.
        std::env::set_var("SSL_CERT_DIR", present.join(":"));
    }
}

/// Gives `rustls-platform-verifier` the application `Context`, found through
/// `ActivityThread.currentApplication()` so the host needn't pass one in.
fn init_platform_verifier(raw_vm: *mut jni::sys::JavaVM) {
    if raw_vm.is_null() {
        eprintln!("scribe-client-ffi: JNI_OnLoad was given no JavaVM");
        return;
    }
    // SAFETY: the loader hands JNI_OnLoad a valid JavaVM for the process.
    let vm = unsafe { JavaVM::from_raw(raw_vm) };
    let result = vm.attach_current_thread(|env| -> Result<(), jni::errors::Error> {
        let context = env
            .call_static_method(
                jni_str!("android/app/ActivityThread"),
                jni_str!("currentApplication"),
                jni_sig!("()Landroid/app/Application;"),
                &[],
            )?
            .l()?;
        rustls_platform_verifier::android::init_with_env(env, context)
    });
    if let Err(e) = result {
        eprintln!(
            "scribe-client-ffi: couldn't initialize rustls-platform-verifier ({e:?}); \
             every HTTPS request will fail certificate verification"
        );
    }
}
