//! What can go wrong between Tumult and another tool, in plain words: what
//! happened, why, and what to do next. No word of the other tool and no key
//! is in it.

use std::path::PathBuf;
use std::time::Duration;

use tumult_core::tool_policy::AddressKind;

/// Why a request to another tool gave nothing to use.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    /// The rules on the key file refuse it.
    #[error(
        "the key file {} can not be used: {reason}. The file must belong to root or to the user \
         that runs Tumult, and only its owner may read it. Make it private with: chmod 600 {}",
        .path.display(), .path.display()
    )]
    KeyFile { path: PathBuf, reason: String },
    /// The key file holds no key.
    #[error(
        "the key file {} holds no key. Put the key in it, on one line and with nothing else",
        .path.display()
    )]
    NoKey { path: PathBuf },
    /// The host has an address that a connector does not reach.
    #[error("{}", refused_address(*.0))]
    Address(AddressKind),
    /// The name of the host leads nowhere.
    #[error(
        "the name of the server could not be found. Check the host in url, and that this machine \
         can look the name up"
    )]
    NameNotFound,
    /// Nobody took the connection.
    #[error(
        "the server could not be reached. Check that it runs, that the host and the port in url \
         are right, and that no firewall is between"
    )]
    NotReached,
    /// The certificate of the server was refused.
    #[error("the connection is not safe, so the key was not sent: {0}")]
    Certificate(Certificate),
    /// No complete answer came in time.
    #[error(
        "the server did not give its whole answer within {} s. Try again later. If it stays so, \
         the server has too much to do",
        .0.as_secs_f64()
    )]
    TooSlow(Duration),
    /// The connection ended in the middle of the answer.
    #[error(
        "the connection ended before the answer was complete, so nothing of it was used. Try \
         again. If it stays so, look at the log of the server or of a proxy before it"
    )]
    CutOff,
    /// The answer is larger than Tumult takes.
    #[error(
        "the answer is larger than {} bytes, so Tumult stopped reading and used nothing of it. \
         Check that url leads to the right server",
        .0
    )]
    TooLarge(usize),
    /// The server sent Tumult to another address.
    #[error(
        "the server sends Tumult to another address, and Tumult does not follow it, because the \
         key would go there too. Open the address in a browser, and put the one where you end in \
         url"
    )]
    Redirected,
    /// The server does not know the key.
    #[error(
        "the server does not take the key. The key is wrong, it has ended, or it is one for \
         something else. Make a new key in the other tool and put it in the key file"
    )]
    SignInRefused,
    /// The key has no right to what was asked.
    #[error(
        "the key has no right to this. Give the user of the key the right to read it in the other \
         tool, or take it out of read"
    )]
    NotAllowed,
    /// The key has no right to send back what Tumult tells of a run.
    #[error(
        "the key may not write there. Give its user the least role that may write, which \
         \"Connect Tumult to your tools\" in the docs names, or set write_back = false"
    )]
    MayNotWrite,
    /// The operator named a data source that the tool does not show.
    #[error(
        "the tool shows no data source with the uid in metrics_source. Copy the uid from the end \
         of the address of its page, and check that the key may use it"
    )]
    NoSuchSource,
    /// The server has no such page.
    #[error(
        "the server has no such page. Check that url is the address of the tool with nothing \
         after it, and that its version is one Tumult knows"
    )]
    NotThere,
    /// Too many requests.
    #[error("the server gets too many requests. {}", when_to_try(*.0))]
    TooMany(Option<Duration>),
    /// The server can not answer now.
    #[error("the server can not answer now (HTTP {status}). {}", when_to_try(*.retry_after))]
    NotNow {
        status: u16,
        retry_after: Option<Duration>,
    },
    /// The server failed.
    #[error("the server failed on the request (HTTP {0}). Look at the log of the server")]
    ServerFailed(u16),
    /// The server did not take the request.
    #[error(
        "the server did not take the request (HTTP {0}). Its version may be one that Tumult does \
         not know"
    )]
    NotTaken(u16),
    /// The answer is a web page or another kind of text.
    #[error(
        "the server answered with a web page or another text, not with data. Check that url is \
         the address of the tool, that no sign-in page is before it, and that its version is one \
         Tumult knows"
    )]
    NotData,
    /// The answer is not valid JSON.
    #[error(
        "the answer says that it is JSON, but it can not be read as JSON. Try again. If it stays \
         so, look at a proxy before the server"
    )]
    BrokenData,
    /// The answer has another form than the documents of the tool give.
    #[error(
        "the answer has another form than Tumult knows. Check that kind and url belong together, \
         and that the version of the tool is one Tumult knows"
    )]
    OtherForm,
    /// The tool took the question and gave no result.
    #[error(
        "the tool took the question and gave no result. Try again later. If it \
         stays so, look in the tool whether it has a problem of its own"
    )]
    NoResult,
    /// The client could not be made.
    #[error(
        "the request could not be made on this machine. Look at the TLS settings of the system"
    )]
    NotMade,
    /// The server took the request, and kept nothing of it.
    #[error(
        "the server answered that it did not keep what Tumult sent. Look at the log of the server"
    )]
    NotKept,
}

impl Problem {
    /// Whether the same request may go well a little later.
    pub(crate) fn may_pass(&self) -> bool {
        matches!(
            self,
            Self::NotReached | Self::CutOff | Self::TooMany(_) | Self::NotNow { .. }
        )
    }

    /// Whether the server refused what was sent, and may take something else.
    #[must_use]
    pub fn is_about_what_was_sent(&self) -> bool {
        matches!(self, Self::NotTaken(_) | Self::NotKept)
    }

    /// How long the server asked to wait, at most one hour.
    #[must_use]
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::TooMany(wait)
            | Self::NotNow {
                retry_after: wait, ..
            } => *wait,
            _ => None,
        }
    }
}

/// Why the certificate of a server was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Certificate {
    /// Signed by a CA this machine does not trust.
    #[error(
        "the certificate of the server is not signed by a CA that this machine trusts. Add the CA \
         to the certificates of the system, or name its PEM file in SSL_CERT_FILE"
    )]
    UnknownIssuer,
    /// It names another host.
    #[error(
        "the certificate of the server is for another name. Use a host in url that the \
         certificate names"
    )]
    OtherName,
    /// It has ended, or does not hold yet.
    #[error(
        "the certificate of the server has ended or does not hold yet. Renew it, and check the \
         clock of this machine"
    )]
    Ended,
    /// Another reason, or TLS failed before the certificate.
    #[error(
        "TLS with the server failed. Check that the port in url is one for https, and the \
         certificate of the server"
    )]
    Other,
}

fn refused_address(kind: AddressKind) -> &'static str {
    match kind {
        AddressKind::Metadata => {
            "the server has a link-local or a cloud metadata address, and Tumult never sends a key \
             there. Check the host in url, and the address its name leads to"
        }
        AddressKind::NoHost => {
            "the server has an address that belongs to no single machine. Check the host in url, \
             and the address its name leads to"
        }
        AddressKind::Private => {
            "the server has a private address, and the connector does not say that it should. If \
             the address is right, add private_address = true to the connector"
        }
        AddressKind::Public => {
            "the server has a public address and url starts with http, so others could read the \
             key on its way. Use https in url"
        }
    }
}

fn when_to_try(wait: Option<Duration>) -> String {
    match wait {
        Some(wait) => format!("It asks to wait {} s. Try again after that", wait.as_secs()),
        None => "Try again in a few minutes".to_string(),
    }
}
