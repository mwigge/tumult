//! The files of an EBA report package, from a zip or from the folder it
//! unpacks to, held to the limits and the rules of the reader: no path
//! outside the package, no symbolic link, only the files of a DORA
//! package, each once.

use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use super::import::{Limits, Refusal};
use super::tables::Template;

/// The file of the package that names its legal entity and date.
pub(crate) const PARAMETERS: &str = "parameters.csv";
/// The file of the package that names its module.
const REPORT: &str = "report.json";
/// The files of the package that the reader does not need.
const CONTROL: [&str; 2] = ["filingindicators.csv", "reportpackage.json"];
/// The tables of a DORA package that Tumult passes over.
const OTHER_TABLES: [&str; 11] = [
    "b_01.01.csv",
    "b_01.02.csv",
    "b_01.03.csv",
    "b_02.01.csv",
    "b_02.03.csv",
    "b_03.01.csv",
    "b_03.02.csv",
    "b_03.03.csv",
    "b_04.01.csv",
    "b_05.02.csv",
    "b_99.01.csv",
];
/// How a zip begins: a file, or an empty archive.
const ZIP_MAGIC: [&[u8]; 2] = [b"PK\x03\x04", b"PK\x05\x06"];

/// What a file of a package is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `parameters.csv`
    Parameters,
    /// `report.json`
    Report,
    /// A file the reader does not need, such as `FilingIndicators.csv`.
    Control,
    /// A table Tumult keeps.
    Table(Template),
    /// A table of a DORA package that Tumult does not keep.
    Skipped,
}

/// One file of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Its path in the package.
    pub(crate) path: String,
    /// Its file name, in lower case.
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) bytes: Vec<u8>,
}

/// Whether `bytes` begin as a zip does.
pub(crate) fn is_zip(bytes: &[u8]) -> bool {
    ZIP_MAGIC.iter().any(|magic| bytes.starts_with(magic))
}

/// The file name of `path`, in lower case.
fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase()
}

/// What the file at `path` of a package is.
fn kind(path: &str) -> Result<Kind, Refusal> {
    let name = file_name(path);
    if name == PARAMETERS {
        return Ok(Kind::Parameters);
    }
    if name == REPORT {
        return Ok(Kind::Report);
    }
    if CONTROL.contains(&name.as_str()) {
        return Ok(Kind::Control);
    }
    if let Some(template) = Template::of_file(&name) {
        return Ok(Kind::Table(template));
    }
    if OTHER_TABLES.contains(&name.as_str()) {
        return Ok(Kind::Skipped);
    }
    Err(Refusal::NotPackageFile(path.to_string()))
}

/// Whether `path` stays inside the package: relative, with `/` only and
/// no `..`.
fn inside(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', '\0'])
        && path.split('/').all(|part| part != "..")
}

/// The bytes a package may still unpack to.
struct Budget {
    left: u64,
    limit: u64,
}

impl Budget {
    fn new(limits: &Limits) -> Self {
        Self {
            left: limits.unpacked_bytes,
            limit: limits.unpacked_bytes,
        }
    }

    /// All of `reader`, when it fits in what is left. It reads one byte
    /// past what is left at most, whatever the file says its size is.
    fn read(
        &mut self,
        reader: impl Read,
        fault: impl Fn(std::io::Error) -> Refusal,
    ) -> Result<Vec<u8>, Refusal> {
        let mut bytes = Vec::new();
        reader
            .take(self.left.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(fault)?;
        let read = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if read > self.left {
            return Err(Refusal::TooMuchUnpacked { limit: self.limit });
        }
        self.left -= read;
        Ok(bytes)
    }
}

/// The files of a package as they are read, each name once.
#[derive(Default)]
struct Files(Vec<Entry>);

impl Files {
    fn add(&mut self, path: String, kind: Kind, bytes: Vec<u8>) -> Result<(), Refusal> {
        let name = file_name(&path);
        if self.0.iter().any(|entry| entry.name == name) {
            return Err(Refusal::Twice(name));
        }
        self.0.push(Entry {
            path,
            name,
            kind,
            bytes,
        });
        Ok(())
    }
}

fn zip_fault(e: impl std::fmt::Display) -> Refusal {
    Refusal::Zip(e.to_string())
}

/// The files of the zip `bytes`.
pub(crate) fn from_zip(bytes: &[u8], limits: &Limits) -> Result<Vec<Entry>, Refusal> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(zip_fault)?;
    if archive.len() > limits.entries {
        return Err(Refusal::TooManyEntries {
            limit: limits.entries,
        });
    }
    let mut budget = Budget::new(limits);
    let mut files = Files::default();
    for index in 0..archive.len() {
        let file = archive.by_index(index).map_err(zip_fault)?;
        let path = file.name().map_err(zip_fault)?.to_string();
        if !inside(&path) || file.enclosed_name().is_none() {
            return Err(Refusal::UnsafePath(path));
        }
        if file.is_symlink() {
            return Err(Refusal::Symlink(path));
        }
        if file.is_dir() {
            continue;
        }
        let kind = kind(&path)?;
        let bytes = budget.read(file, zip_fault)?;
        files.add(path, kind, bytes)?;
    }
    Ok(files.0)
}

/// The walk of a folder: what it found so far and what is left.
struct Walk {
    budget: Budget,
    files: Files,
    seen: usize,
    limit: usize,
}

fn io_fault(path: &Path) -> impl Fn(std::io::Error) -> Refusal + '_ {
    move |e| Refusal::Io {
        path: path.display().to_string(),
        cause: e.to_string(),
    }
}

impl Walk {
    /// Read the folder `dir`, whose path in the package is `prefix`.
    fn folder(&mut self, dir: &Path, prefix: &str) -> Result<(), Refusal> {
        let mut children = Vec::new();
        for child in std::fs::read_dir(dir).map_err(io_fault(dir))? {
            children.push(child.map_err(io_fault(dir))?.path());
        }
        children.sort();
        for child in children {
            self.child(&child, prefix)?;
        }
        Ok(())
    }

    fn child(&mut self, path: &Path, prefix: &str) -> Result<(), Refusal> {
        self.seen += 1;
        if self.seen > self.limit {
            return Err(Refusal::TooManyEntries { limit: self.limit });
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let inner = format!("{prefix}{name}");
        let meta = std::fs::symlink_metadata(path).map_err(io_fault(path))?;
        if meta.file_type().is_symlink() {
            return Err(Refusal::Symlink(inner));
        }
        if meta.is_dir() {
            return self.folder(path, &format!("{inner}/"));
        }
        let kind = kind(&inner)?;
        let file = File::open(path).map_err(io_fault(path))?;
        let bytes = self.budget.read(file, io_fault(path))?;
        self.files.add(inner, kind, bytes)
    }
}

/// The files of the folder `dir`, with paths relative to it.
pub(crate) fn from_folder(dir: &Path, limits: &Limits) -> Result<Vec<Entry>, Refusal> {
    let mut walk = Walk {
        budget: Budget::new(limits),
        files: Files::default(),
        seen: 0,
        limit: limits.entries,
    };
    walk.folder(dir, "")?;
    Ok(walk.files.0)
}

/// A zip of `entries`, by path. Each entry has the same time and mode, so
/// the same files give the same bytes.
pub(crate) fn to_zip(entries: &[Entry]) -> Result<Vec<u8>, Refusal> {
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for entry in sorted {
        zip.start_file(entry.path.as_str(), options)
            .map_err(zip_fault)?;
        zip.write_all(&entry.bytes).map_err(zip_fault)?;
    }
    Ok(zip.finish().map_err(zip_fault)?.into_inner())
}
