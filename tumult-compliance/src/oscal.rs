//! A subset of OSCAL 1.2.1 in JSON: the objects of the catalog and the
//! profile models that the DORA exports use.
//!
//! Each type is one object of the NIST JSON schema, with its field names.
//! Every list of OSCAL holds at least one item, so an empty list is left
//! out. A field the subset does not hold is refused on read, so a document
//! read back is the document written.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The OSCAL version of every document: the newest that both
/// compliance-trestle and oscal-cli read.
pub const OSCAL_VERSION: &str = "1.2.1";
/// The namespace of the props that Tumult defines. It never changes.
pub const TUMULT_NS: &str = "https://tumult.rs/ns/oscal";
/// The namespace of the `method` prop of an assessment method.
pub const RMF_NS: &str = "http://csrc.nist.gov/ns/rmf";

/// A catalog document: `{"catalog": ...}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogDocument {
    pub catalog: Catalog,
}

/// A catalog: its groups of controls and the documents they cite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Catalog {
    pub uuid: Uuid,
    pub metadata: Metadata,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_matter: Option<BackMatter>,
}

/// A profile document: `{"profile": ...}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileDocument {
    pub profile: Profile,
}

/// A profile: the controls it takes from a catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Profile {
    pub uuid: Uuid,
    pub metadata: Metadata,
    pub imports: Vec<Import>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<Merge>,
}

/// The catalog a profile reads and the controls it takes from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Import {
    pub href: String,
    pub include_controls: Vec<SelectControls>,
}

/// Controls named by their ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SelectControls {
    pub with_ids: Vec<String>,
}

/// How a resolved profile is laid out. `as-is` keeps the groups of the
/// catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Merge {
    pub as_is: bool,
}

/// What a document is, its version and when it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Metadata {
    pub title: String,
    pub last_modified: String,
    pub version: String,
    pub oscal_version: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remarks: Option<String>,
}

/// A group of controls, or of groups. OSCAL lets a group hold one or the
/// other, not both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<Control>,
}

/// One control: here, one row of the requirement registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Control {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<Property>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

/// A named piece of text of a group or a control, such as its statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Part {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<Property>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prose: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

impl Part {
    /// A part with an id, a name and prose, and nothing else yet.
    #[must_use]
    pub fn new(id: String, name: &str, prose: &str) -> Self {
        Self {
            id: Some(id),
            name: name.to_owned(),
            title: None,
            props: Vec::new(),
            prose: Some(prose.to_owned()),
            parts: Vec::new(),
        }
    }
}

/// A name and a value. With no `ns`, the name is one that OSCAL defines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Property {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ns: Option<String>,
    pub value: String,
}

impl Property {
    /// A prop that OSCAL defines, such as `label`.
    #[must_use]
    pub fn oscal(name: &str, value: impl Into<String>) -> Self {
        Self {
            name: name.to_owned(),
            ns: None,
            value: value.into(),
        }
    }

    /// A prop that Tumult defines, in [`TUMULT_NS`].
    #[must_use]
    pub fn tumult(name: &str, value: impl Into<String>) -> Self {
        Self::in_ns(TUMULT_NS, name, value)
    }

    /// A prop in another namespace.
    #[must_use]
    pub fn in_ns(ns: &str, name: &str, value: impl Into<String>) -> Self {
        Self {
            name: name.to_owned(),
            ns: Some(ns.to_owned()),
            value: value.into(),
        }
    }
}

/// A link to a resource: the law on EUR-Lex, or a resource of the back
/// matter as `#<uuid>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Link {
    pub href: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// The documents a document cites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct BackMatter {
    pub resources: Vec<Resource>,
}

/// One document that is cited, such as an act of EU law.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Resource {
    pub uuid: Uuid,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<Property>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub document_ids: Vec<DocumentId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rlinks: Vec<Rlink>,
}

/// An identifier of a document, such as its ELI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DocumentId {
    pub identifier: String,
}

/// Where a cited document can be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Rlink {
    pub href: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
}
