//! The reader of a register of information that a financial entity
//! imports (DORA gap G9). It takes what entities hold: the EBA report
//! package as a zip, the folder it unpacks to, or one table file.
//!
//! It keeps four templates, read by the DPM codes of their header in any
//! order:
//!
//! | Template | What | Columns kept |
//! |---|---|---|
//! | `B_06.01` | the functions | `c0010` to `c0100` |
//! | `B_05.01` | the ICT third-party service providers | `c0010` to `c0080`, `c0110`, `c0120` |
//! | `B_02.02` | the ICT services that support each function | `c0010` to `c0090`, `c0130` to `c0180` |
//! | `B_07.01` | the assessment of each ICT service | `c0010` to `c0120` |
//!
//! The cost columns of `B_05.01` and the notice periods and governing law
//! of `B_02.02` are read and dropped. The other templates of the package
//! are passed over.
//!
//! The reader refuses only a file it cannot read safely or whole: one too
//! large, a zip that unpacks too far or holds too many entries, a path
//! outside the package, a symbolic link, a file that is not part of a DORA
//! package, a column a template does not have, or a key column that is
//! missing. A fault in the data is kept with a warning, since Tumult is
//! not the validator of the register: an unknown EBA code stays as it is,
//! and a date or an hour that does not read is left empty.
//!
//! Personal data is not kept. A provider that is not a legal person keeps
//! no name. A code that names a person (a passport or a national identity
//! number, a code of a type the EBA list does not have, or any code of a
//! provider that is an individual) is kept as its SHA-256, so the tables
//! still join. An email address in a text is removed. A row that lost
//! data says so (`redacted`).

use std::path::Path;

use chrono::NaiveDate;
use serde_json::Value;
use tumult_core::compliance::lei_is_valid;
use tumult_lake::RoiPackage;

use super::package::{self, Entry, Kind};
use super::tables::{self, Template, Warnings};

/// How the files of a register write a day.
pub(crate) const DAY_FORMAT: &str = "%Y-%m-%d";
/// The part of the URL of the DORA entry point before its version.
const DORA_MODULE: &str = "/fws/dora/";
/// The module whose columns the reader knows.
const KNOWN_MODULE: &str = "4.0";

/// How much the reader reads before it refuses a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest file, in bytes.
    pub file_bytes: u64,
    /// The most entries of a package: files and folders.
    pub entries: usize,
    /// The most bytes the files of a package unpack to, together.
    pub unpacked_bytes: u64,
}

impl Limits {
    /// 64 MiB in, 64 entries, 512 MiB unpacked.
    pub const DEFAULT: Self = Self {
        file_bytes: 64 * 1024 * 1024,
        entries: 64,
        unpacked_bytes: 512 * 1024 * 1024,
    };
}

/// Why a file was not read. Nothing of a refused file is kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the file is {size} bytes, more than the {limit} bytes an import reads")]
    TooLarge { size: u64, limit: u64 },
    #[error("the package holds more than {limit} entries")]
    TooManyEntries { limit: usize },
    #[error("the package unpacks to more than {limit} bytes")]
    TooMuchUnpacked { limit: u64 },
    #[error("'{0}' is a path outside the package")]
    UnsafePath(String),
    #[error("'{0}' is a symbolic link; a package holds files and folders only")]
    Symlink(String),
    #[error("'{0}' is not a file of an EBA report package for DORA")]
    NotPackageFile(String),
    #[error("the package holds {0} twice")]
    Twice(String),
    #[error(
        "'{0}' is not a table Tumult reads: give b_02.02.csv, b_05.01.csv, b_06.01.csv or \
         b_07.01.csv, or the package"
    )]
    NotATable(String),
    #[error(
        "the package holds none of the tables Tumult reads: b_02.02.csv, b_05.01.csv, \
         b_06.01.csv or b_07.01.csv"
    )]
    NoTable,
    #[error("not a zip file: {0}")]
    Zip(String),
    #[error("cannot read {path}: {cause}")]
    Io { path: String, cause: String },
    #[error("{0} is not UTF-8")]
    NotUtf8(String),
    #[error("{file} line {line}: {cause}")]
    Csv {
        file: String,
        line: u64,
        cause: String,
    },
    #[error("{file}: column '{column}' is not a column of {table}")]
    UnknownColumn {
        file: String,
        column: String,
        table: &'static str,
    },
    #[error("{file}: column '{column}' is given twice")]
    DuplicateColumn { file: String, column: String },
    #[error("{file}: the key column {column} is missing")]
    MissingKey { file: String, column: &'static str },
    #[error("a table file does not name its legal entity: give its LEI")]
    NoEntity,
    #[error(
        "the package has no parameters.csv, so it does not name its legal entity: give its LEI"
    )]
    NoParameters,
    #[error("'{0}' is not a valid LEI")]
    InvalidLei(String),
    #[error("the package is the register of {file}, not of {given}")]
    OtherEntity { file: String, given: String },
    #[error("parameters.csv: {0}")]
    Parameters(String),
    #[error("report.json is not JSON: {0}")]
    Report(String),
}

/// What a file of the register holds, and the templates the reader
/// passed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub package: RoiPackage,
    /// The table files of the package that Tumult does not keep, by name.
    pub skipped: Vec<String>,
}

/// Read the file `name` with the content `bytes`: a report package as a
/// zip, or one table file such as `b_06.01.csv`. `lei` names the legal
/// entity: a table file needs it, and a package that names another one is
/// refused.
///
/// # Errors
/// Returns why the file is refused; see the module docs.
pub fn read(
    name: &str,
    bytes: &[u8],
    lei: Option<&str>,
    limits: &Limits,
) -> Result<Imported, Refusal> {
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if size > limits.file_bytes {
        return Err(Refusal::TooLarge {
            size,
            limit: limits.file_bytes,
        });
    }
    if package::is_zip(bytes) {
        return from_entries(package::from_zip(bytes, limits)?, lei);
    }
    let template = Template::of_file(name).ok_or_else(|| Refusal::NotATable(name.to_string()))?;
    let lei = checked(lei.ok_or(Refusal::NoEntity)?)?;
    let mut package = RoiPackage {
        lei,
        ..RoiPackage::default()
    };
    let mut warnings = Warnings::default();
    tables::read_into(&mut package, &[(template, name, bytes)], &mut warnings)?;
    package.warnings = warnings.into_list();
    Ok(Imported {
        package,
        skipped: Vec::new(),
    })
}

/// Pack the folder `dir`, a report package as an RoI tool unpacks it,
/// into a zip that [`read`] takes. The folder is held to `limits` and to
/// the same rules as a zip. The same folder gives the same bytes.
///
/// # Errors
/// Returns why the folder is refused; see the module docs.
pub fn pack_folder(dir: &Path, limits: &Limits) -> Result<Vec<u8>, Refusal> {
    let entries = package::from_folder(dir, limits)?;
    package::to_zip(&entries)
}

/// `lei`, when its check digits hold.
fn checked(lei: &str) -> Result<String, Refusal> {
    if !lei_is_valid(lei) {
        return Err(Refusal::InvalidLei(lei.to_string()));
    }
    Ok(lei.to_string())
}

fn from_entries(entries: Vec<Entry>, lei: Option<&str>) -> Result<Imported, Refusal> {
    let mut warnings = Warnings::default();
    let parameters = entries.iter().find(|entry| entry.kind == Kind::Parameters);
    let mut package = match parameters {
        Some(entry) => subject(&entry.bytes, lei)?,
        None => RoiPackage {
            lei: checked(lei.ok_or(Refusal::NoParameters)?)?,
            ..RoiPackage::default()
        },
    };
    package.module = match entries.iter().find(|entry| entry.kind == Kind::Report) {
        Some(entry) => module(&entry.bytes, &mut warnings)?,
        None => {
            warnings.note("the package has no report.json, so its module is not known");
            None
        }
    };
    let tables: Vec<(Template, &str, &[u8])> = entries
        .iter()
        .filter_map(|entry| match entry.kind {
            Kind::Table(template) => Some((template, entry.name.as_str(), entry.bytes.as_slice())),
            _ => None,
        })
        .collect();
    if tables.is_empty() {
        return Err(Refusal::NoTable);
    }
    tables::read_into(&mut package, &tables, &mut warnings)?;
    package.warnings = warnings.into_list();
    let mut skipped: Vec<String> = entries
        .into_iter()
        .filter(|entry| entry.kind == Kind::Skipped)
        .map(|entry| entry.name)
        .collect();
    skipped.sort();
    Ok(Imported { package, skipped })
}

/// The legal entity, the scope and the reference date that
/// `parameters.csv` gives, checked against `lei` when one is given.
fn subject(bytes: &[u8], lei: Option<&str>) -> Result<RoiPackage, Refusal> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| Refusal::NotUtf8(package::PARAMETERS.to_string()))?;
    let values = parameters(text)?;
    let value = |name: &str| {
        values
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .ok_or_else(|| Refusal::Parameters(format!("no {name}")))
    };
    let entity = value("entityID")?;
    let period = value("refPeriod")?;
    let (file_lei, scope) = entity_id(entity).ok_or_else(|| {
        Refusal::Parameters(format!(
            "entityID '{entity}' is not rs:<LEI>.IND or rs:<LEI>.CON"
        ))
    })?;
    if !lei_is_valid(file_lei) {
        return Err(Refusal::Parameters(format!(
            "'{file_lei}' is not a valid LEI"
        )));
    }
    if let Some(given) = lei.filter(|given| *given != file_lei) {
        return Err(Refusal::OtherEntity {
            file: file_lei.to_string(),
            given: given.to_string(),
        });
    }
    let ref_date = NaiveDate::parse_from_str(period, DAY_FORMAT).map_err(|_| {
        Refusal::Parameters(format!(
            "refPeriod '{period}' is not a date like 2026-12-31"
        ))
    })?;
    Ok(RoiPackage {
        lei: file_lei.to_string(),
        scope: Some(scope.to_string()),
        ref_date: Some(ref_date),
        ..RoiPackage::default()
    })
}

/// The pairs of `parameters.csv`: a header `name,value`, then a line per
/// parameter.
fn parameters(text: &str) -> Result<Vec<(String, String)>, Refusal> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut pairs = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| Refusal::Parameters(e.to_string()))?;
        let name = record.get(0).unwrap_or_default().trim();
        let value = record.get(1).unwrap_or_default().trim();
        pairs.push((name.to_string(), value.to_string()));
    }
    Ok(pairs)
}

/// The LEI and the scope of an `entityID` such as `rs:<LEI>.IND`.
fn entity_id(entity: &str) -> Option<(&str, &str)> {
    let (lei, scope) = entity.strip_prefix("rs:")?.rsplit_once('.')?;
    ["IND", "CON"].contains(&scope).then_some((lei, scope))
}

/// The module `report.json` extends, such as `dora/4.0`, with a warning
/// when it names none or another version.
fn module(bytes: &[u8], warnings: &mut Warnings) -> Result<Option<String>, Refusal> {
    let report: Value =
        serde_json::from_slice(bytes).map_err(|e| Refusal::Report(e.to_string()))?;
    let extends = report["documentInfo"]["extends"].as_array();
    let version = extends
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find_map(|url| url.split_once(DORA_MODULE))
        .map(|(_, rest)| rest.split('/').next().unwrap_or_default());
    let Some(version) = version else {
        warnings.note("report.json: the package names no DORA module");
        return Ok(None);
    };
    if version != KNOWN_MODULE {
        warnings.note(&format!(
            "report.json: the package is for module dora/{version}; Tumult reads the columns \
             of dora/{KNOWN_MODULE}"
        ));
    }
    Ok(Some(format!("dora/{version}")))
}
