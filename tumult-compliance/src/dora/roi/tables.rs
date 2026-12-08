//! The four table files of a register that Tumult keeps, read by header
//! into typed rows. Each cell is trimmed, and an empty cell is `None`.
//! The EBA codes are checked against the lists of [`super::codes`] and
//! kept as they are. The personal data is dropped or hashed here, before
//! a row leaves the reader.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use sha2::{Digest, Sha256};
use tumult_lake::{RoiAssessment, RoiFunction, RoiPackage, RoiProvider, RoiServiceLink};

use super::codes::{
    self, Criticality, Impact, Member, CODE_TYPES, INDIVIDUAL, LEGAL_PERSON, PERSON_TYPES,
    SERVICE_TYPES,
};
use super::import::{Refusal, DAY_FORMAT};

/// The most warnings an import gives; the rest are counted.
const MAX_WARNINGS: usize = 100;
/// What an email address in a text is replaced with.
const EMAIL_REMOVED: &str = "[email removed]";

/// A template that Tumult keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Template {
    /// `B_06.01`
    Functions,
    /// `B_05.01`
    Providers,
    /// `B_02.02`
    ServiceLinks,
    /// `B_07.01`
    Assessments,
}

/// The DPM columns `c0010` to `c0180`, as many as a template has.
const COLUMNS: [&str; 18] = [
    "c0010", "c0020", "c0030", "c0040", "c0050", "c0060", "c0070", "c0080", "c0090", "c0100",
    "c0110", "c0120", "c0130", "c0140", "c0150", "c0160", "c0170", "c0180",
];

impl Template {
    /// Every template, the providers first: their individuals are known
    /// before the other tables are read.
    const ALL: [Self; 4] = [
        Self::Providers,
        Self::Functions,
        Self::ServiceLinks,
        Self::Assessments,
    ];

    /// The name of its table file in a package.
    fn file_name(self) -> &'static str {
        match self {
            Self::Functions => "b_06.01.csv",
            Self::Providers => "b_05.01.csv",
            Self::ServiceLinks => "b_02.02.csv",
            Self::Assessments => "b_07.01.csv",
        }
    }

    /// The template as the EBA names it.
    fn id(self) -> &'static str {
        match self {
            Self::Functions => "B_06.01",
            Self::Providers => "B_05.01",
            Self::ServiceLinks => "B_02.02",
            Self::Assessments => "B_07.01",
        }
    }

    /// Its columns, all of them: those it keeps and those it drops.
    fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Functions => &COLUMNS[..10],
            Self::Providers | Self::Assessments => &COLUMNS[..12],
            Self::ServiceLinks => &COLUMNS[..],
        }
    }

    /// The columns of its key (EBA data model).
    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Functions => &["c0010", "c0040"],
            Self::Providers => &["c0010"],
            Self::ServiceLinks => &[
                "c0010", "c0020", "c0030", "c0050", "c0060", "c0130", "c0150", "c0160",
            ],
            Self::Assessments => &["c0010", "c0020", "c0040"],
        }
    }

    /// The template whose table file is named `name`, in any case.
    pub(crate) fn of_file(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|template| template.file_name().eq_ignore_ascii_case(name))
    }
}

/// One warning, and how many more rows gave it.
struct Warning {
    file: String,
    line: u64,
    text: String,
    more: usize,
}

impl Warning {
    fn render(&self) -> String {
        if self.file.is_empty() {
            return self.text.clone();
        }
        let head = format!("{} line {}: {}", self.file, self.line, self.text);
        match self.more {
            0 => head,
            1 => format!("{head} (and 1 more row)"),
            more => format!("{head} (and {more} more rows)"),
        }
    }
}

/// The warnings of an import, in the order they were first found. The
/// same warning on many rows of a file is given once, with a count.
#[derive(Default)]
pub(crate) struct Warnings {
    list: Vec<Warning>,
    seen: HashMap<(String, String), usize>,
}

impl Warnings {
    /// A warning about the file as a whole.
    pub(crate) fn note(&mut self, text: &str) {
        self.list.push(Warning {
            file: String::new(),
            line: 0,
            text: text.to_string(),
            more: 0,
        });
    }

    fn add(&mut self, file: &str, line: u64, text: String) {
        let key = (file.to_string(), text);
        if let Some(&index) = self.seen.get(&key) {
            self.list[index].more += 1;
            return;
        }
        self.seen.insert(key.clone(), self.list.len());
        self.list.push(Warning {
            file: key.0,
            line,
            text: key.1,
            more: 0,
        });
    }

    /// The warnings as text, at most [`MAX_WARNINGS`] and a count of the
    /// rest.
    pub(crate) fn into_list(self) -> Vec<String> {
        let total = self.list.len();
        let mut list: Vec<String> = self
            .list
            .iter()
            .take(MAX_WARNINGS)
            .map(Warning::render)
            .collect();
        if total > MAX_WARNINGS {
            list.push(format!("and {} more warnings", total - MAX_WARNINGS));
        }
        list
    }
}

/// Read each of `tables` into `package`, the providers first.
pub(crate) fn read_into(
    package: &mut RoiPackage,
    tables: &[(Template, &str, &[u8])],
    warnings: &mut Warnings,
) -> Result<(), Refusal> {
    let mut redactor = Redactor::default();
    for template in Template::ALL {
        for (_, file, bytes) in tables.iter().filter(|(t, _, _)| *t == template) {
            let rows = rows(template, file, bytes, warnings)?;
            let mut keys = Keys::new(template);
            for (line, cells) in &rows {
                let mut row = Row {
                    template,
                    file,
                    line: *line,
                    cells,
                    warnings: &mut *warnings,
                    redacted: false,
                };
                keys.check(&mut row);
                match template {
                    Template::Functions => package.functions.push(row.function()),
                    Template::Providers => package.providers.push(row.provider(&mut redactor)),
                    Template::ServiceLinks => {
                        package.service_links.push(row.service_link(&redactor));
                    }
                    Template::Assessments => package.assessments.push(row.assessment(&redactor)),
                }
            }
        }
    }
    Ok(())
}

/// The rows of the table file `file`: each with its line and its cells in
/// the order of the columns of `template`, empty where the file has no
/// column.
fn rows(
    template: Template,
    file: &str,
    bytes: &[u8],
    warnings: &mut Warnings,
) -> Result<Vec<(u64, Vec<String>)>, Refusal> {
    let text = std::str::from_utf8(bytes).map_err(|_| Refusal::NotUtf8(file.to_string()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(text.as_bytes());
    let fault = |e: csv::Error| Refusal::Csv {
        file: file.to_string(),
        line: e.position().map_or(1, csv::Position::line),
        cause: e.to_string(),
    };
    let header = reader.headers().map_err(fault)?.clone();
    let at = positions(template, file, &header)?;
    let missing: Vec<&str> = template
        .columns()
        .iter()
        .zip(&at)
        .filter(|(_, position)| position.is_none())
        .map(|(column, _)| *column)
        .collect();
    if !missing.is_empty() {
        warnings.note(&format!(
            "{file}: no column {}; their cells read as empty",
            missing.join(", ")
        ));
    }
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(fault)?;
        let line = record.position().map_or(0, csv::Position::line);
        let cells = at
            .iter()
            .map(|position| {
                position
                    .and_then(|p| record.get(p))
                    .map_or("", str::trim)
                    .to_string()
            })
            .collect();
        rows.push((line, cells));
    }
    Ok(rows)
}

/// For each column of `template`, where `header` has it.
fn positions(
    template: Template,
    file: &str,
    header: &csv::StringRecord,
) -> Result<Vec<Option<usize>>, Refusal> {
    let columns = template.columns();
    let mut at = vec![None; columns.len()];
    for (position, cell) in header.iter().enumerate() {
        let column = cell.trim().to_ascii_lowercase();
        let Some(index) = columns.iter().position(|c| *c == column) else {
            return Err(Refusal::UnknownColumn {
                file: file.to_string(),
                column: cell.trim().to_string(),
                table: template.id(),
            });
        };
        if at[index].is_some() {
            return Err(Refusal::DuplicateColumn {
                file: file.to_string(),
                column,
            });
        }
        at[index] = Some(position);
    }
    for key in template.keys() {
        if at[index(template, key)].is_none() {
            return Err(Refusal::MissingKey {
                file: file.to_string(),
                column: key,
            });
        }
    }
    Ok(at)
}

/// Where `column` is among the columns of `template`.
fn index(template: Template, column: &str) -> usize {
    template
        .columns()
        .iter()
        .position(|c| *c == column)
        .unwrap_or_default()
}

/// The keys of a table read so far, and the line each came first.
struct Keys {
    columns: Vec<usize>,
    first: HashMap<Vec<String>, u64>,
}

impl Keys {
    fn new(template: Template) -> Self {
        Self {
            columns: template
                .keys()
                .iter()
                .map(|key| index(template, key))
                .collect(),
            first: HashMap::new(),
        }
    }

    /// Warn when a key cell of `row` is empty, or when its key came before.
    fn check(&mut self, row: &mut Row<'_>) {
        let columns = row.template.columns();
        if let Some(&empty) = self.columns.iter().find(|&&c| row.cells[c].is_empty()) {
            row.warn(format!("key column {} is empty", columns[empty]));
            return;
        }
        let key: Vec<String> = self.columns.iter().map(|&c| row.cells[c].clone()).collect();
        if let Some(first) = self.first.get(&key) {
            row.warn(format!("the key of line {first} again"));
            return;
        }
        self.first.insert(key, row.line);
    }
}

/// The codes of the providers that are individuals, as the file gives
/// them: they are hashed in every table.
#[derive(Default)]
struct Redactor {
    individuals: HashSet<String>,
}

impl Redactor {
    /// `code` as it is kept: its SHA-256 when it names a person or its
    /// type is not known, else as it is.
    fn code(
        &self,
        code: Option<String>,
        code_type: Option<&str>,
        redacted: &mut bool,
    ) -> Option<String> {
        let code = code?;
        let known = code_type.is_some_and(|t| is_member(CODE_TYPES, t));
        let personal = !known
            || code_type.is_some_and(codes::is_personal_code_type)
            || self.individuals.contains(&code);
        if !personal {
            return Some(code);
        }
        *redacted = true;
        Some(hashed(&code))
    }
}

/// `sha256:` and the SHA-256 of `value`, in lower-case hex.
fn hashed(value: &str) -> String {
    let digest: String = Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{digest}")
}

fn is_member(list: &[Member], code: &str) -> bool {
    list.iter().any(|member| member.code == code)
}

/// Whether `token`, a word of a text, is an email address: a name, `@`,
/// and a domain with a dot inside it.
fn is_email(token: &str) -> bool {
    let Some((name, domain)) = token.split_once('@') else {
        return false;
    };
    let domain = domain.trim_end_matches(|c: char| !c.is_alphanumeric());
    !name.is_empty() && domain.trim_matches('.').contains('.')
}

/// One row of a table, as it is read.
struct Row<'a> {
    template: Template,
    file: &'a str,
    line: u64,
    cells: &'a [String],
    warnings: &'a mut Warnings,
    /// Whether the reader removed personal data from the row.
    redacted: bool,
}

impl Row<'_> {
    fn warn(&mut self, text: String) {
        self.warnings.add(self.file, self.line, text);
    }

    /// The cell of `column`, or `None` when it is empty.
    fn text(&self, column: &str) -> Option<String> {
        let cell = &self.cells[index(self.template, column)];
        (!cell.is_empty()).then(|| cell.clone())
    }

    /// The code of `column`, with a warning when `known` does not take it.
    fn code(&mut self, column: &str, known: impl Fn(&str) -> bool, what: &str) -> Option<String> {
        let code = self.text(column)?;
        if !known(&code) {
            self.warn(format!("{column} '{code}' is not {what} of the EBA list"));
        }
        Some(code)
    }

    /// The type of code of `column`, with a warning when the list does not
    /// have it. The code of `code_column` is then kept as its hash.
    fn code_type(&mut self, column: &str, code_column: &str) -> Option<String> {
        let code_type = self.text(column)?;
        if is_member(CODE_TYPES, &code_type) {
            return Some(code_type);
        }
        let note = match self.text(code_column) {
            Some(_) => "; the code is kept as its hash",
            None => "",
        };
        self.warn(format!(
            "{column} '{code_type}' is not a type of code of the EBA list{note}"
        ));
        Some(code_type)
    }

    fn date(&mut self, column: &str) -> Option<NaiveDate> {
        let text = self.text(column)?;
        let day = NaiveDate::parse_from_str(&text, DAY_FORMAT).ok();
        if day.is_none() {
            self.warn(format!("{column} '{text}' is not a date like 2026-12-31"));
        }
        day
    }

    fn hours(&mut self, column: &str) -> Option<u32> {
        let text = self.text(column)?;
        let hours = text.parse().ok();
        if hours.is_none() {
            self.warn(format!("{column} '{text}' is not a whole number of hours"));
        }
        hours
    }

    /// The text of `column`, with each email address in it removed.
    fn free_text(&mut self, column: &str) -> Option<String> {
        let text = self.text(column)?;
        let words: Vec<&str> = text.split(' ').collect();
        if !words.iter().any(|word| is_email(word)) {
            return Some(text);
        }
        self.redacted = true;
        let kept: Vec<&str> = words
            .into_iter()
            .map(|word| if is_email(word) { EMAIL_REMOVED } else { word })
            .collect();
        Some(kept.join(" "))
    }

    fn service_type(&mut self, column: &str) -> Option<String> {
        self.code(
            column,
            |c| is_member(SERVICE_TYPES, c),
            "a type of ICT service",
        )
    }

    /// A row of `B_06.01`.
    fn function(mut self) -> RoiFunction {
        let code = self.text("c0010");
        let activity = self.code(
            "c0020",
            |c| codes::ACTIVITIES.iter().any(|a| a.code == c),
            "a licensed activity",
        );
        let name = self.free_text("c0030");
        let lei = self.text("c0040");
        let criticality = self.code(
            "c0050",
            |c| Criticality::ALL.iter().any(|m| m.code() == c),
            "a criticality",
        );
        let reasons = self.free_text("c0060");
        let assessed_on = self.date("c0070");
        let rto_hours = self.hours("c0080");
        let rpo_hours = self.hours("c0090");
        let impact = self.code(
            "c0100",
            |c| Impact::ALL.iter().any(|m| m.code() == c),
            "an impact",
        );
        RoiFunction {
            line: self.line,
            code,
            activity,
            name,
            lei,
            criticality,
            reasons,
            assessed_on,
            rto_hours,
            rpo_hours,
            impact,
            redacted: self.redacted,
        }
    }

    /// A row of `B_05.01`. A provider that is not a legal person keeps no
    /// name, and the codes of an individual are hashed in every table.
    fn provider(mut self, redactor: &mut Redactor) -> RoiProvider {
        let code_type = self.code_type("c0020", "c0010");
        let other_code_type = self.code_type("c0040", "c0030");
        let person_type = self.text("c0070");
        if let Some(person) = person_type
            .as_deref()
            .filter(|p| !is_member(PERSON_TYPES, p))
        {
            self.warn(format!(
                "c0070 '{person}' is not a type of person of the EBA list; the names are not kept"
            ));
        }
        let parent_code_type = self.code_type("c0120", "c0110");
        if person_type.as_deref() == Some(INDIVIDUAL) {
            redactor.individuals.extend(
                [self.text("c0010"), self.text("c0030")]
                    .into_iter()
                    .flatten(),
            );
        }
        let legal = person_type.as_deref() == Some(LEGAL_PERSON);
        let mut redacted = false;
        let mut name = |column: &str| {
            let name = self.text(column);
            if legal || name.is_none() {
                return name;
            }
            redacted = true;
            None
        };
        let legal_name = name("c0050");
        let latin_name = name("c0060");
        let code = redactor.code(self.text("c0010"), code_type.as_deref(), &mut redacted);
        let other_code = redactor.code(
            self.text("c0030"),
            other_code_type.as_deref(),
            &mut redacted,
        );
        let parent_code = redactor.code(
            self.text("c0110"),
            parent_code_type.as_deref(),
            &mut redacted,
        );
        RoiProvider {
            line: self.line,
            code,
            code_type,
            other_code,
            other_code_type,
            legal_name,
            latin_name,
            person_type,
            hq_country: self.text("c0080"),
            parent_code,
            parent_code_type,
            redacted,
        }
    }

    /// A row of `B_02.02`.
    fn service_link(mut self, redactor: &Redactor) -> RoiServiceLink {
        let provider_code_type = self.code_type("c0040", "c0030");
        let service_type = self.service_type("c0060");
        let starts_on = self.date("c0070");
        let ends_on = self.date("c0080");
        let mut redacted = false;
        let provider_code = redactor.code(
            self.text("c0030"),
            provider_code_type.as_deref(),
            &mut redacted,
        );
        RoiServiceLink {
            line: self.line,
            contract_ref: self.text("c0010"),
            entity_lei: self.text("c0020"),
            provider_code,
            provider_code_type,
            function_code: self.text("c0050"),
            service_type,
            starts_on,
            ends_on,
            termination_reason: self.text("c0090"),
            provision_country: self.text("c0130"),
            stores_data: self.text("c0140"),
            storage_country: self.text("c0150"),
            processing_country: self.text("c0160"),
            sensitiveness: self.text("c0170"),
            reliance: self.text("c0180"),
            redacted,
        }
    }

    /// A row of `B_07.01`.
    fn assessment(mut self, redactor: &Redactor) -> RoiAssessment {
        let provider_code_type = self.code_type("c0030", "c0020");
        let service_type = self.service_type("c0040");
        let last_audit_on = self.date("c0070");
        let alternatives_text = self.free_text("c0120");
        let mut redacted = self.redacted;
        let provider_code = redactor.code(
            self.text("c0020"),
            provider_code_type.as_deref(),
            &mut redacted,
        );
        RoiAssessment {
            line: self.line,
            contract_ref: self.text("c0010"),
            provider_code,
            provider_code_type,
            service_type,
            substitutability: self.text("c0050"),
            substitutability_reason: self.text("c0060"),
            last_audit_on,
            exit_plan: self.text("c0080"),
            reintegration: self.text("c0090"),
            discontinuing_impact: self.text("c0100"),
            alternatives: self.text("c0110"),
            alternatives_text,
            redacted,
        }
    }
}
