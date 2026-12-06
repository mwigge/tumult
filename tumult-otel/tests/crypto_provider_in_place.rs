//! The install keeps a TLS crypto provider the process has already.
//!
//! A process has one provider, so this file holds one test: it runs in a
//! process of its own.

use rustls::crypto::{aws_lc_rs, CryptoProvider};

#[test]
fn the_install_keeps_a_provider_that_is_in_place_and_does_not_panic() {
    let mut first = aws_lc_rs::default_provider();
    first.cipher_suites.truncate(1);
    first
        .install_default()
        .expect("the first provider of the process");

    tumult_otel::tls::install_crypto_provider();

    let kept = CryptoProvider::get_default().expect("a provider");
    assert_eq!(kept.cipher_suites.len(), 1, "{kept:?}");
}
