//! The TLS crypto provider each binary installs at start.
//!
//! A process has one provider, so this file holds one test: it runs in a
//! process of its own.

use rustls::crypto::{aws_lc_rs, CryptoProvider};

#[test]
fn the_install_makes_aws_lc_rs_the_provider_of_the_process() {
    assert!(
        CryptoProvider::get_default().is_none(),
        "a provider before the install"
    );

    tumult_otel::tls::install_crypto_provider();

    let installed = CryptoProvider::get_default().expect("a provider after the install");
    assert_eq!(
        format!("{installed:?}"),
        format!("{:?}", aws_lc_rs::default_provider())
    );
}
