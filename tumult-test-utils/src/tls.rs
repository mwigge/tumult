//! A private certificate authority made in the test, and a server
//! certificate it signed, for tests of a client or a server over TLS.
//!
//! Nothing is read from or written to the machine's own trust store: a
//! client trusts the CA only when the test gives it [`TestCa::ca_pem`].

use std::path::{Path, PathBuf};

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};

/// A CA and one server certificate it signed, in PEM.
pub struct TestCa {
    /// The certificate of the CA: what a client trusts.
    pub ca_pem: String,
    /// The server certificate, signed by the CA.
    pub cert_pem: String,
    /// The private key of the server certificate (PKCS #8).
    pub key_pem: String,
}

/// Where [`TestCa::write_to`] put the three files.
pub struct TestCaFiles {
    /// The certificate of the CA (`ca.pem`).
    pub ca: PathBuf,
    /// The server certificate (`tls.crt`).
    pub cert: PathBuf,
    /// The key of the server certificate (`tls.key`).
    pub key: PathBuf,
}

impl TestCa {
    /// A new CA, and a server certificate it signed for `names`: host
    /// names such as `localhost`, or IP addresses such as `127.0.0.1`.
    ///
    /// # Panics
    ///
    /// When a key or a certificate cannot be made, or a name is not a valid
    /// host name or address.
    #[must_use]
    pub fn new(names: &[&str]) -> Self {
        let mut ca = CertificateParams::new(Vec::<String>::new()).expect("CA parameters");
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.distinguished_name
            .push(DnType::CommonName, "Tumult test CA");
        ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ca_key = KeyPair::generate().expect("CA key");
        let ca_pem = ca.self_signed(&ca_key).expect("CA certificate").pem();
        let issuer = Issuer::new(ca, ca_key);

        let names: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
        let mut server = CertificateParams::new(names).expect("server certificate names");
        server
            .distinguished_name
            .push(DnType::CommonName, "tumult test server");
        server.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let server_key = KeyPair::generate().expect("server key");
        let cert_pem = server
            .signed_by(&server_key, &issuer)
            .expect("server certificate")
            .pem();
        Self {
            ca_pem,
            cert_pem,
            key_pem: server_key.serialize_pem(),
        }
    }

    /// One self-signed certificate for `names` that is marked as a CA, as
    /// `openssl req -x509` makes it by default. It is its own CA: `ca_pem`
    /// and `cert_pem` are the same certificate.
    ///
    /// # Panics
    ///
    /// When the key or the certificate cannot be made, or a name is not a
    /// valid host name or address.
    #[must_use]
    pub fn self_signed_marked_as_ca(names: &[&str]) -> Self {
        let names: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
        let mut params = CertificateParams::new(names).expect("certificate names");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params
            .distinguished_name
            .push(DnType::CommonName, "tumult self-signed test server");
        let key = KeyPair::generate().expect("a key");
        let cert_pem = params.self_signed(&key).expect("a certificate").pem();
        Self {
            ca_pem: cert_pem.clone(),
            cert_pem,
            key_pem: key.serialize_pem(),
        }
    }

    /// Writes `ca.pem`, `tls.crt` and `tls.key` into `dir`.
    ///
    /// # Panics
    ///
    /// When a file cannot be written.
    #[must_use]
    pub fn write_to(&self, dir: &Path) -> TestCaFiles {
        let files = TestCaFiles {
            ca: dir.join("ca.pem"),
            cert: dir.join("tls.crt"),
            key: dir.join("tls.key"),
        };
        std::fs::write(&files.ca, &self.ca_pem).expect("write ca.pem");
        std::fs::write(&files.cert, &self.cert_pem).expect("write tls.crt");
        std::fs::write(&files.key, &self.key_pem).expect("write tls.key");
        files
    }
}
