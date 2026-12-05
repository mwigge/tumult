//! The TLS crypto provider of a Tumult process.
//!
//! The workspace builds rustls with two crypto providers, ring and
//! aws-lc-rs, so rustls cannot choose one by itself. A client that takes
//! the provider of the process, such as the Kubernetes client, then panics.
//! So each binary calls [`install_crypto_provider`] once, at start.

/// Makes aws-lc-rs the TLS crypto provider of the process: the provider of
/// the daemon's servers and of the OTLP exporter. A provider that is in
/// place already stays, and the call does not panic.
pub fn install_crypto_provider() {
    // An error only says the process has a provider already. It stays: a
    // process keeps the first provider it got.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
