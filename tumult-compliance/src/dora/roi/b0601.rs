//! The writer of template `B_06.01` of the register of information: the
//! function register as one row per function, in the codes and the DPM
//! column order the EBA takes (data point model 4.0).
//!
//! One row, column by column:
//!
//! | Column | Field | Source in `org.yaml` | Format |
//! |---|---|---|---|
//! | `c0010` | Function identifier | `roi_code` | `F` and a number |
//! | `c0020` | Licensed activity | the one entry of `licensed_activities` | an `eba_TA` code |
//! | `c0030` | Function name | `name`, else `id` | text |
//! | `c0040` | LEI of the financial entity | `lei`, else the only legal entity | 20 characters |
//! | `c0050` | Criticality or importance assessment | `tier`, when `last_assessed` is set | `eba_BT:x28` for critical or important, `eba_BT:x29` for other, `eba_BT:x21` when not assessed |
//! | `c0060` | Reasons for criticality or importance | `reasons` | text of 300 characters at most, or empty |
//! | `c0070` | Date of the last assessment | `last_assessed` | `yyyy-mm-dd`, `9999-12-31` when not assessed |
//! | `c0080` | Recovery time objective | `rto_s` | whole hours, rounded up, at least `1`; `0` when not set |
//! | `c0090` | Recovery point objective | `rpo_s` | as `c0080` |
//! | `c0100` | Impact of discontinuing the function | `impact` | an `eba_ZZ` code; `eba_ZZ:x799` (not assessed) when not set |
//!
//! The rules:
//!
//! * RTO and RPO are rounded up to whole hours, so a row never states a
//!   better time than the one declared: 7200 s is `2`, 5400 s is `2`, and
//!   under an hour is `1`. A value that changes gives a warning.
//! * A function with no `last_assessed` date was never assessed: `c0050`
//!   is `eba_BT:x21` and `c0070` is `9999-12-31`, and only then. Each such
//!   function gives a warning.
//! * Reasons of more than 300 characters (the ITS limit) refuse the
//!   export. `tumult org check` warns above 255, the length in the EBA
//!   data model.
//!
//! Only active functions are written, in the order of the file. The writer
//! refuses a register the authority would reject and lists every fault it
//! finds, so a refused export writes nothing.

use std::collections::{BTreeMap, BTreeSet};

use tumult_core::compliance::lei_is_valid;
use tumult_lake::IctFunction;

use super::check::{is_roi_code, REASONS_MAX};
use super::codes::{self, Criticality, Impact, B0601_COLUMNS};
use crate::dora::model::{format_day, parse_day};
use crate::dora::register::{Register, UNSPECIFIED_ACTIVITY};

/// The date `c0070` holds for a function whose criticality was never
/// assessed.
pub const NOT_ASSESSED: &str = "9999-12-31";
/// The EBA module the file is made for.
pub const MODULE: &str = "dora/4.0";
/// The name of the table file in an EBA report package.
pub const FILE_NAME: &str = "b_06.01.csv";
const SECONDS_PER_HOUR: f64 = 3_600.0;

/// One row of `B_06.01`, in the values a register file carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct B0601Row {
    /// `c0010`
    pub code: String,
    /// `c0020`, an `eba_TA` code.
    pub activity: &'static str,
    /// `c0030`
    pub name: String,
    /// `c0040`
    pub lei: String,
    /// `c0050`
    pub criticality: Criticality,
    /// `c0060`, empty when the function gives none.
    pub reasons: String,
    /// `c0070`, a date or [`NOT_ASSESSED`].
    pub assessed: String,
    /// `c0080`
    pub rto_h: u64,
    /// `c0090`
    pub rpo_h: u64,
    /// `c0100`
    pub impact: Impact,
}

impl B0601Row {
    /// The cells of the row, in the order of [`B0601_COLUMNS`].
    #[must_use]
    pub fn cells(&self) -> [String; 10] {
        [
            self.code.clone(),
            self.activity.to_string(),
            self.name.clone(),
            self.lei.clone(),
            self.criticality.code().to_string(),
            self.reasons.clone(),
            self.assessed.clone(),
            self.rto_h.to_string(),
            self.rpo_h.to_string(),
            self.impact.code().to_string(),
        ]
    }
}

/// The rows of a register that can be exported, and what the reader
/// should know about them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Export {
    pub rows: Vec<B0601Row>,
    /// A rounded RTO or RPO, a function never assessed.
    pub warnings: Vec<String>,
}

impl Export {
    /// The table file: UTF-8, comma separated, a header of the DPM column
    /// codes, one line per row. A cell with a comma, a quote or a line
    /// break is quoted.
    #[must_use]
    pub fn csv(&self) -> String {
        let header: Vec<&str> = B0601_COLUMNS.iter().map(|column| column.code).collect();
        let mut out = header.join(",");
        out.push('\n');
        for row in &self.rows {
            let cells: Vec<String> = row.cells().iter().map(|cell| field(cell)).collect();
            out.push_str(&cells.join(","));
            out.push('\n');
        }
        out
    }
}

/// A cell as RFC 4180 writes it: in quotes, with each quote doubled, when
/// it holds a comma, a quote or a line break.
fn field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        return format!("\"{}\"", value.replace('"', "\"\""));
    }
    value.to_string()
}

/// `seconds` in whole hours, rounded up and at least one; `0` when not
/// set, which the EBA reads as not defined.
#[must_use]
pub fn hours(seconds: Option<f64>) -> u64 {
    let Some(seconds) = seconds else {
        return 0;
    };
    // The parser keeps a time finite and not negative, and a cast from a
    // float saturates, so no value wraps.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = (seconds / SECONDS_PER_HOUR).ceil() as u64;
    whole.max(1)
}

/// How many faults a refusal lists, in words: `1 fault to fix`.
#[must_use]
pub fn to_fix(faults: usize) -> String {
    if faults == 1 {
        return "1 fault to fix".to_string();
    }
    format!("{faults} faults to fix")
}

/// The rows of `B_06.01` for the active functions of `register`, of the
/// legal entity `lei` when one is named.
///
/// # Errors
/// Returns every fault that stops the export, in the order of the file:
/// a function with no licensed activity or `roi_code`, a value outside an
/// EBA list, a key taken twice, an undeclared `lei`, or no function.
pub fn export(register: &Register, lei: Option<&str>) -> Result<Export, Vec<String>> {
    let declared = |lei: &str| register.ict.legal_entities.iter().any(|e| e.lei == lei);
    if let Some(lei) = lei.filter(|lei| !declared(lei)) {
        return Err(vec![format!(
            "legal entity '{lei}' is not declared in the org file"
        )]);
    }
    let active: Vec<&IctFunction> = register
        .ict
        .functions
        .iter()
        .filter(|f| f.active && lei.is_none_or(|lei| f.lei == lei))
        .collect();
    if active.is_empty() {
        let of = lei.map(|lei| format!(" for legal entity '{lei}'"));
        return Err(vec![format!(
            "the org file declares no active function{}",
            of.unwrap_or_default()
        )]);
    }
    let mut export = Export::default();
    let mut ids = Vec::new();
    let mut faults = Vec::new();
    let mut seen = BTreeSet::new();
    for function in &active {
        let id = function.function_id.as_str();
        if !seen.insert(id) {
            continue;
        }
        let activities = active.iter().filter(|f| f.function_id == id).count();
        if activities > 1 {
            faults.push(format!(
                "function '{id}' lists {activities} licensed activities; B_06.01 needs a \
                 roi_code for each, so declare one function per activity"
            ));
            continue;
        }
        match row(function, register.roi_codes.get(id)) {
            Ok(row) => {
                warn(function, &row, &mut export.warnings);
                ids.push(id);
                export.rows.push(row);
            }
            Err(mut found) => faults.append(&mut found),
        }
    }
    faults.extend(taken_twice(&ids, &export.rows));
    if faults.is_empty() {
        return Ok(export);
    }
    Err(faults)
}

/// The row of one function, or every fault that stops it.
fn row(function: &IctFunction, code: Option<&String>) -> Result<B0601Row, Vec<String>> {
    let id = function.function_id.as_str();
    match (
        roi_code(id, code),
        activity(function),
        name(function),
        lei(function),
        impact(function),
        reasons(function),
        assessed(function),
    ) {
        (Ok(code), Ok(activity), Ok(()), Ok(()), Ok(impact), Ok(()), Ok(assessed)) => {
            Ok(B0601Row {
                code: code.clone(),
                activity,
                name: function.name.clone(),
                lei: function.lei.clone(),
                criticality: criticality(&function.tier, assessed.is_some()),
                reasons: function.reasons.clone().unwrap_or_default(),
                assessed: assessed.unwrap_or_else(|| NOT_ASSESSED.to_string()),
                rto_h: hours(function.rto_s),
                rpo_h: hours(function.rpo_s),
                impact,
            })
        }
        (code, activity, name, lei, impact, reasons, assessed) => Err([
            code.err(),
            activity.err(),
            name.err(),
            lei.err(),
            impact.err(),
            reasons.err(),
            assessed.err(),
        ]
        .into_iter()
        .flatten()
        .collect()),
    }
}

fn roi_code<'a>(id: &str, code: Option<&'a String>) -> Result<&'a String, String> {
    let Some(code) = code else {
        return Err(format!(
            "function '{id}': no roi_code; B_06.01 needs the code of the function in your \
             register of information, such as F1"
        ));
    };
    if !is_roi_code(code) {
        return Err(format!(
            "function '{id}': roi_code '{code}' is not F and a number, such as F1"
        ));
    }
    Ok(code)
}

fn activity(function: &IctFunction) -> Result<&'static str, String> {
    let id = &function.function_id;
    if function.licensed_activity == UNSPECIFIED_ACTIVITY {
        return Err(format!(
            "function '{id}': no licensed activity; B_06.01 needs one: an eba_TA code, \
             payment-services or supporting-function"
        ));
    }
    codes::activity(&function.licensed_activity)
        .map(|activity| activity.code)
        .ok_or_else(|| {
            format!(
                "function '{id}': licensed activity '{}' is not in the EBA list",
                function.licensed_activity
            )
        })
}

fn name(function: &IctFunction) -> Result<(), String> {
    if function.name.trim().is_empty() {
        return Err(format!(
            "function '{}': the name is empty; B_06.01 needs one",
            function.function_id
        ));
    }
    Ok(())
}

fn lei(function: &IctFunction) -> Result<(), String> {
    if lei_is_valid(&function.lei) {
        return Ok(());
    }
    Err(format!(
        "function '{}': '{}' is not a valid LEI",
        function.function_id, function.lei
    ))
}

/// The impact of a function; not assessed when it names none.
fn impact(function: &IctFunction) -> Result<Impact, String> {
    let Some(word) = function.impact.as_deref() else {
        return Ok(Impact::NotAssessed);
    };
    Impact::from_word(word).ok_or_else(|| {
        let words: Vec<&str> = Impact::ALL.iter().map(|impact| impact.word()).collect();
        format!(
            "function '{}': unknown impact '{word}' ({})",
            function.function_id,
            words.join("|")
        )
    })
}

/// Reasons are counted in characters, not bytes.
fn reasons(function: &IctFunction) -> Result<(), String> {
    let length = function
        .reasons
        .as_deref()
        .map_or(0, |reasons| reasons.chars().count());
    if length > REASONS_MAX {
        return Err(format!(
            "function '{}': reasons has {length} characters; B_06.01 takes {REASONS_MAX} at \
             most",
            function.function_id
        ));
    }
    Ok(())
}

/// The date of the last assessment as `yyyy-mm-dd`; `None` when there was
/// none, also when the date given is the sentinel.
fn assessed(function: &IctFunction) -> Result<Option<String>, String> {
    let Some(date) = function.last_assessed.as_deref() else {
        return Ok(None);
    };
    if date.trim() == NOT_ASSESSED {
        return Ok(None);
    }
    let Some(day) = parse_day(date) else {
        return Err(format!(
            "function '{}': last_assessed '{date}' is not a YYYY-MM-DD date",
            function.function_id
        ));
    };
    Ok(Some(format_day(day)))
}

/// `c0050`: the tier, once the function was assessed.
fn criticality(tier: &str, assessed: bool) -> Criticality {
    if !assessed {
        return Criticality::NotAssessed;
    }
    match tier {
        "critical" | "important" => Criticality::CriticalOrImportant,
        _ => Criticality::NotCriticalOrImportant,
    }
}

/// What the reader should know about a written row: a time that changed
/// when rounded, and an assessment that was never made.
fn warn(function: &IctFunction, row: &B0601Row, warnings: &mut Vec<String>) {
    let id = &function.function_id;
    let times = [
        ("rto_s", function.rto_s, row.rto_h),
        ("rpo_s", function.rpo_s, row.rpo_h),
    ];
    for (what, seconds, hours) in times {
        let Some(seconds) = seconds else {
            continue;
        };
        // An hour count far past what a float holds exactly is far past
        // any declared time too.
        #[allow(clippy::cast_precision_loss)]
        let stated = hours as f64 * SECONDS_PER_HOUR;
        if stated > seconds {
            warnings.push(format!(
                "function '{id}': {what} {seconds} is not a whole number of hours; B_06.01 \
                 rounds it up to {hours}"
            ));
        }
    }
    if row.criticality == Criticality::NotAssessed {
        warnings.push(format!(
            "function '{id}': no last_assessed date, so B_06.01 says the assessment was not \
             performed ({}, {NOT_ASSESSED})",
            Criticality::NotAssessed.code()
        ));
    }
}

/// The faults of two rows of one legal entity with one key: the
/// `roi_code`, or the name and the licensed activity. `ids` are the function ids of
/// `rows`.
fn taken_twice(ids: &[&str], rows: &[B0601Row]) -> Vec<String> {
    let mut faults = Vec::new();
    let mut codes: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    let mut names: BTreeMap<(&str, &str, &str), &str> = BTreeMap::new();
    for (&id, row) in ids.iter().zip(rows) {
        let first = *codes
            .entry((row.lei.as_str(), row.code.as_str()))
            .or_insert(id);
        if first != id {
            faults.push(format!(
                "roi_code '{}' is declared twice for legal entity '{}': by '{first}' and by \
                 '{id}'",
                row.code, row.lei
            ));
        }
        let first = *names
            .entry((row.lei.as_str(), row.activity, row.name.as_str()))
            .or_insert(id);
        if first != id {
            faults.push(format!(
                "functions '{first}' and '{id}' of legal entity '{}' have the same name '{}' \
                 and licensed activity {}",
                row.lei, row.name, row.activity
            ));
        }
    }
    faults
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dora::register::parse;

    const LEI: &str = "529900T8BM49AURSDO55";
    const OTHER_LEI: &str = "506700GE1G29325QX363";

    /// A credit institution with three functions: one assessed critical,
    /// one assessed other, one never assessed.
    const ORG: &str = "\
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Bank
    profile: full
functions:
  - id: cif-0042
    name: Checkout
    tier: critical
    licensed_activities: [payment-services]
    impact: high
    reasons: customer payments
    last_assessed: 2026-09-01
    rto_s: 7200
    rpo_s: 5400
    roi_code: F1
  - id: cif-0043
    name: Ledger
    tier: other
    licensed_activities: [eba_TA:x162]
    last_assessed: 2026-10-15
    roi_code: F2
  - id: ops-0003
    name: Messaging
    tier: important
    licensed_activities: [supporting-function]
    roi_code: F3
";

    const HEADER: &str = "c0010,c0020,c0030,c0040,c0050,c0060,c0070,c0080,c0090,c0100\n";

    fn register(text: &str) -> Register {
        parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn exported(text: &str) -> Export {
        export(&register(text), None).unwrap_or_else(|faults| panic!("{faults:?}\n{text}"))
    }

    fn faults(register: &Register) -> Vec<String> {
        match export(register, None) {
            Err(faults) => faults,
            Ok(export) => panic!("expected a refusal, got {export:?}"),
        }
    }

    fn faults_of(text: &str) -> Vec<String> {
        faults(&register(text))
    }

    #[test]
    fn a_register_becomes_one_line_per_function_under_the_dpm_header() {
        let export = exported(ORG);
        assert_eq!(
            export.csv(),
            format!(
                "{HEADER}\
                 F1,eba_TA:x28,Checkout,{LEI},eba_BT:x28,customer payments,2026-09-01,2,2,eba_ZZ:x793\n\
                 F2,eba_TA:x162,Ledger,{LEI},eba_BT:x29,,2026-10-15,0,0,eba_ZZ:x799\n\
                 F3,eba_TA:x276,Messaging,{LEI},eba_BT:x21,,9999-12-31,0,0,eba_ZZ:x799\n"
            )
        );
        assert_eq!(
            export.warnings,
            [
                "function 'cif-0042': rpo_s 5400 is not a whole number of hours; B_06.01 \
                 rounds it up to 2",
                "function 'ops-0003': no last_assessed date, so B_06.01 says the assessment \
                 was not performed (eba_BT:x21, 9999-12-31)",
            ]
        );
    }

    #[test]
    fn a_count_of_faults_reads_as_words() {
        assert_eq!(to_fix(1), "1 fault to fix");
        assert_eq!(to_fix(2), "2 faults to fix");
        assert_eq!(to_fix(12), "12 faults to fix");
    }

    #[test]
    fn the_header_is_the_dpm_codes_of_b_06_01() {
        let codes: Vec<&str> = B0601_COLUMNS.iter().map(|c| c.code).collect();
        assert_eq!(format!("{}\n", codes.join(",")), HEADER);
        assert!(exported(ORG).csv().starts_with(HEADER));
    }

    /// The rule of the round: never state a better time than the one
    /// declared.
    #[test]
    fn rto_and_rpo_are_whole_hours_rounded_up() {
        assert_eq!(hours(Some(7_200.0)), 2);
        assert_eq!(hours(Some(5_400.0)), 2);
        assert_eq!(hours(Some(3_600.0)), 1);
        assert_eq!(hours(Some(3_601.0)), 2);
        assert_eq!(hours(Some(1.0)), 1);
        assert_eq!(hours(Some(0.0)), 1);
        assert_eq!(hours(Some(86_400.0)), 24);
        assert_eq!(hours(None), 0);
    }

    #[test]
    fn a_time_that_changes_when_rounded_gives_a_warning() {
        let text = |rto: &str| {
            ORG.replace("rto_s: 7200", &format!("rto_s: {rto}"))
                .replace("    rpo_s: 5400\n", "")
                .replace(
                    "    roi_code: F3\n",
                    "    roi_code: F3\n    last_assessed: 2026-01-02\n",
                )
        };
        assert_eq!(exported(&text("7200")).warnings, Vec::<String>::new());
        assert_eq!(
            exported(&text("900")).warnings,
            [
                "function 'cif-0042': rto_s 900 is not a whole number of hours; B_06.01 rounds \
              it up to 1"
            ]
        );
        assert_eq!(
            exported(&text("0")).warnings,
            [
                "function 'cif-0042': rto_s 0 is not a whole number of hours; B_06.01 rounds it \
              up to 1"
            ]
        );
        assert_eq!(exported(&text("0")).rows[0].rto_h, 1);
    }

    /// `c0050` is `eba_BT:x21` exactly when `c0070` is `9999-12-31`.
    #[test]
    fn a_function_never_assessed_says_x21_with_the_sentinel_date() {
        let rows = exported(ORG).rows;
        let pairs: Vec<(Criticality, &str)> = rows
            .iter()
            .map(|r| (r.criticality, r.assessed.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                (Criticality::CriticalOrImportant, "2026-09-01"),
                (Criticality::NotCriticalOrImportant, "2026-10-15"),
                (Criticality::NotAssessed, NOT_ASSESSED),
            ]
        );
        let assessed = ORG.replace(
            "    roi_code: F3\n",
            "    roi_code: F3\n    last_assessed: 2026-11-30\n",
        );
        let row = &exported(&assessed).rows[2];
        assert_eq!(
            (row.criticality, row.assessed.as_str()),
            (Criticality::CriticalOrImportant, "2026-11-30")
        );
    }

    /// A date typed as the sentinel is no assessment either.
    #[test]
    fn a_declared_sentinel_date_is_not_an_assessment() {
        let text = ORG.replace("last_assessed: 2026-09-01", "last_assessed: 9999-12-31");
        let row = &exported(&text).rows[0];
        assert_eq!(
            (row.criticality, row.assessed.as_str()),
            (Criticality::NotAssessed, NOT_ASSESSED)
        );
    }

    #[test]
    fn a_date_is_written_as_yyyy_mm_dd() {
        let mut register = register(ORG);
        register.ict.functions[0].last_assessed = Some(" 2026-09-01T10:00:00Z".to_string());
        let export = export(&register, None).unwrap();
        assert_eq!(export.rows[0].assessed, "2026-09-01");
    }

    #[test]
    fn an_impact_is_its_eba_code_and_not_assessed_when_missing() {
        for (word, code) in [
            ("low", "eba_ZZ:x791"),
            ("medium", "eba_ZZ:x792"),
            ("high", "eba_ZZ:x793"),
            ("not_assessed", "eba_ZZ:x799"),
        ] {
            let text = ORG.replace("impact: high", &format!("impact: {word}"));
            assert_eq!(exported(&text).rows[0].impact.code(), code, "{word}");
        }
        assert_eq!(exported(ORG).rows[1].impact, Impact::NotAssessed);
    }

    /// Each cell holds one of the four characters that need quotes.
    #[test]
    fn a_cell_with_a_comma_a_quote_or_a_line_break_is_quoted() {
        let text = ORG
            .replace("name: Checkout", "name: 'Checkout, web'")
            .replace("reasons: customer payments", "reasons: 'say \"pay\"'")
            .replace(
                "    roi_code: F2\n",
                "    roi_code: F2\n    reasons: \"one\\ntwo\"\n",
            )
            .replace(
                "    roi_code: F3\n",
                "    roi_code: F3\n    reasons: \"one\\rtwo\"\n",
            );
        assert_eq!(
            exported(&text).csv(),
            format!(
                "{HEADER}\
                 F1,eba_TA:x28,\"Checkout, web\",{LEI},eba_BT:x28,\"say \"\"pay\"\"\",2026-09-01,2,2,eba_ZZ:x793\n\
                 F2,eba_TA:x162,Ledger,{LEI},eba_BT:x29,\"one\ntwo\",2026-10-15,0,0,eba_ZZ:x799\n\
                 F3,eba_TA:x276,Messaging,{LEI},eba_BT:x21,\"one\rtwo\",9999-12-31,0,0,eba_ZZ:x799\n"
            )
        );
    }

    #[test]
    fn a_retired_function_is_not_written() {
        let text = ORG.replace("tier: other", "tier: other\n    retired: true");
        let codes: Vec<String> = exported(&text).rows.into_iter().map(|r| r.code).collect();
        assert_eq!(codes, ["F1", "F3"]);
    }

    /// A refusal names what to fix for every function at once.
    #[test]
    fn every_fault_of_the_register_is_listed_in_file_order() {
        let text = ORG
            .replace("    roi_code: F1\n", "")
            .replace("[eba_TA:x162]", "[e-money]")
            .replace("impact: high", "impact: severe")
            .replace("    licensed_activities: [supporting-function]\n", "");
        assert_eq!(
            faults_of(&text),
            [
                "function 'cif-0042': no roi_code; B_06.01 needs the code of the function in \
                 your register of information, such as F1",
                "function 'cif-0042': unknown impact 'severe' (low|medium|high|not_assessed)",
                "function 'cif-0043': licensed activity 'e-money' is not in the EBA list",
                "function 'ops-0003': no licensed activity; B_06.01 needs one: an eba_TA code, \
                 payment-services or supporting-function",
            ]
        );
    }

    #[test]
    fn a_roi_code_that_is_not_f_and_a_number_is_refused() {
        assert_eq!(
            faults_of(&ORG.replace("roi_code: F2", "roi_code: f2")),
            ["function 'cif-0043': roi_code 'f2' is not F and a number, such as F1"]
        );
    }

    #[test]
    fn a_function_with_two_activities_is_refused_once() {
        let text = ORG.replace("[payment-services]", "[payment-services, eba_TA:x180]");
        assert_eq!(
            faults_of(&text),
            [
                "function 'cif-0042' lists 2 licensed activities; B_06.01 needs a roi_code for \
              each, so declare one function per activity"
            ]
        );
    }

    #[test]
    fn reasons_of_more_than_300_characters_are_refused() {
        let text = |n: usize| ORG.replace("customer payments", &"ö".repeat(n));
        assert_eq!(
            faults_of(&text(301)),
            ["function 'cif-0042': reasons has 301 characters; B_06.01 takes 300 at most"]
        );
        assert_eq!(exported(&text(300)).rows[0].reasons.chars().count(), 300);
    }

    /// A register built in code, not read from a file, may hold what the
    /// parser refuses: the writer checks it too.
    #[test]
    fn a_bad_lei_an_empty_name_and_a_bad_date_are_refused() {
        let mut register = register(ORG);
        register.ict.functions[0].lei = String::new();
        register.ict.functions[1].name = "  ".to_string();
        register.ict.functions[2].last_assessed = Some("last week".to_string());
        assert_eq!(
            faults(&register),
            [
                "function 'cif-0042': '' is not a valid LEI",
                "function 'cif-0043': the name is empty; B_06.01 needs one",
                "function 'ops-0003': last_assessed 'last week' is not a YYYY-MM-DD date",
            ]
        );
    }

    #[test]
    fn a_roi_code_taken_twice_in_one_legal_entity_is_refused() {
        let text = ORG.replace("roi_code: F3", "roi_code: F1");
        assert_eq!(
            faults_of(&text),
            [format!(
                "roi_code 'F1' is declared twice for legal entity '{LEI}': by 'cif-0042' and \
                 by 'ops-0003'"
            )]
        );
    }

    fn two_entities(text: &str) -> String {
        text.replace(
            "functions:",
            &format!("  - {{lei: {OTHER_LEI}, name: Other, profile: full}}\nfunctions:"),
        )
        .replace("tier: critical", &format!("tier: critical\n    lei: {LEI}"))
        .replace("tier: other", &format!("tier: other\n    lei: {LEI}"))
        .replace(
            "tier: important",
            &format!("tier: important\n    lei: {OTHER_LEI}"),
        )
    }

    #[test]
    fn one_roi_code_in_two_legal_entities_passes() {
        let text = two_entities(&ORG.replace("roi_code: F3", "roi_code: F1"));
        let keys: Vec<(String, String)> = exported(&text)
            .rows
            .into_iter()
            .map(|r| (r.lei, r.code))
            .collect();
        assert_eq!(
            keys,
            [
                (LEI.to_string(), "F1".to_string()),
                (LEI.to_string(), "F2".to_string()),
                (OTHER_LEI.to_string(), "F1".to_string()),
            ]
        );
    }

    /// The register of information keys a function by its legal entity,
    /// licensed activity and name. A short name and its code are one
    /// activity.
    #[test]
    fn one_name_and_activity_twice_in_one_legal_entity_is_refused() {
        let text = ORG
            .replace("name: Ledger", "name: Checkout")
            .replace("[eba_TA:x162]", "[eba_TA:x28]");
        assert_eq!(
            faults_of(&text),
            [format!(
                "functions 'cif-0042' and 'cif-0043' of legal entity '{LEI}' have the same name \
                 'Checkout' and licensed activity eba_TA:x28"
            )]
        );
        let other_entity = two_entities(&text.replace("tier: other", "tier: important"));
        assert!(export(&register(&other_entity), None).is_ok());
    }

    #[test]
    fn a_named_legal_entity_exports_only_its_functions() {
        let register = register(&two_entities(ORG));
        let rows = export(&register, Some(OTHER_LEI)).unwrap().rows;
        let codes: Vec<&str> = rows.iter().map(|r| r.code.as_str()).collect();
        assert_eq!(codes, ["F3"]);
        assert_eq!(export(&register, Some(LEI)).unwrap().rows.len(), 2);
        assert_eq!(export(&register, None).unwrap().rows.len(), 3);
    }

    /// A fault of another legal entity does not stop the export of one.
    #[test]
    fn a_fault_of_another_legal_entity_does_not_stop_the_export() {
        let register = register(&two_entities(&ORG.replace("    roi_code: F3\n", "")));
        assert!(export(&register, None).is_err());
        assert_eq!(export(&register, Some(LEI)).unwrap().rows.len(), 2);
    }

    #[test]
    fn an_undeclared_legal_entity_or_no_function_is_refused() {
        let register = register(ORG);
        assert_eq!(
            export(&register, Some(OTHER_LEI)),
            Err(vec![format!(
                "legal entity '{OTHER_LEI}' is not declared in the org file"
            )])
        );
        assert_eq!(
            export(&Register::default(), None),
            Err(vec!["the org file declares no active function".to_string()])
        );
        let two = self::register(&two_entities(ORG).replace(
            &format!("tier: important\n    lei: {OTHER_LEI}"),
            &format!("tier: important\n    lei: {OTHER_LEI}\n    retired: true"),
        ));
        assert_eq!(
            export(&two, Some(OTHER_LEI)),
            Err(vec![format!(
                "the org file declares no active function for legal entity '{OTHER_LEI}'"
            )])
        );
    }

    /// Deterministic pseudo-random stream for the property test.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }

        fn pick<T: Clone>(&mut self, from: &[T]) -> T {
            let at = usize::try_from(self.next()).unwrap() % from.len();
            from[at].clone()
        }

        /// `bad` one time in ten, else `good`.
        fn rarely<T>(&mut self, good: T, bad: T) -> T {
            if self.next().is_multiple_of(10) {
                bad
            } else {
                good
            }
        }

        fn text(&mut self) -> String {
            let parts = ["a", "ö", ",", "\"", "\n", "\r", " ", "Zahlung", "–", "x"];
            let length = usize::try_from(self.next() % 320).unwrap();
            (0..length).map(|_| self.pick(&parts)).collect()
        }

        fn function(&mut self, n: usize, roi_codes: &mut BTreeMap<String, String>) -> IctFunction {
            let id = format!("cif-{n:04}");
            let bad_code = self.pick(&[Some("F1".to_string()), Some("f9".to_string()), None]);
            if let Some(code) = self.rarely(Some(format!("F{}", n + 1)), bad_code) {
                roi_codes.insert(id.clone(), code);
            }
            let lei = self.pick(&[LEI, OTHER_LEI]);
            let name = format!("{} {n}", self.pick(&["Checkout", "a, \"b\"", "Zahlung\nö"]));
            let bad_name = self.pick(&["", "Checkout 0"]).to_string();
            let activity = self.pick(&[
                "payment-services",
                "supporting-function",
                "eba_TA:x162",
                "eba_TA:x180",
            ]);
            let bad_activity = self.pick(&[UNSPECIFIED_ACTIVITY, "e-money"]);
            let assessed = self.pick(&[
                None,
                Some("2026-09-01".to_string()),
                Some(NOT_ASSESSED.to_string()),
            ]);
            let impact = self.pick(&[
                None,
                Some("low".to_string()),
                Some("high".to_string()),
                Some("not_assessed".to_string()),
            ]);
            IctFunction {
                function_id: id,
                register_code: String::new(),
                lei: self.rarely(lei, "529900T8BM49AURSDO56").to_string(),
                name: self.rarely(name, bad_name),
                licensed_activity: self.rarely(activity, bad_activity).to_string(),
                tier: self.pick(&["critical", "important", "other"]).to_string(),
                reasons: Some(self.text()),
                last_assessed: self.rarely(assessed, Some("soon".to_string())),
                rto_s: self.pick(&[None, Some(0.0), Some(5_400.0), Some(7_200.0), Some(1e9)]),
                rpo_s: self.pick(&[None, Some(1.0), Some(3_600.0), Some(86_399.0)]),
                impact: self.rarely(impact, Some("severe".to_string())),
                org_unit: None,
                declared: Vec::new(),
                test_plan: Vec::new(),
                active: self.pick(&[true, true, true, false]),
            }
        }

        fn register(&mut self) -> Register {
            let mut register = Register::default();
            let count = usize::try_from(self.next() % 6).unwrap();
            for n in 0..count {
                let function = self.function(n, &mut register.roi_codes);
                register.ict.functions.push(function);
            }
            register
        }
    }

    /// The fields of each record of `csv` (RFC 4180, LF between records).
    fn records(csv: &str) -> Vec<Vec<String>> {
        let mut records = Vec::new();
        let mut record = Vec::new();
        let mut field = String::new();
        let mut quoted = false;
        let mut chars = csv.chars().peekable();
        while let Some(c) = chars.next() {
            match (quoted, c) {
                (true, '"') if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                (true, '"') => quoted = false,
                (true, c) => field.push(c),
                (false, '"') => quoted = true,
                (false, ',') => record.push(std::mem::take(&mut field)),
                (false, '\n') => {
                    record.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut record));
                }
                (false, c) => field.push(c),
            }
        }
        assert!(
            field.is_empty() && record.is_empty(),
            "the file ends a line"
        );
        records
    }

    /// Every written row has the ten columns, closed columns hold only
    /// codes of their EBA list, and `x21` goes with `9999-12-31`. A
    /// refusal always says why.
    #[test]
    fn property_every_written_row_has_ten_columns_and_only_list_codes() {
        let activities: BTreeSet<&str> = codes::ACTIVITIES.iter().map(|a| a.code).collect();
        let criticality: Vec<&str> = Criticality::ALL.iter().map(|c| c.code()).collect();
        let impacts: Vec<&str> = Impact::ALL.iter().map(|i| i.code()).collect();
        let mut rng = Lcg(42);
        let mut written = 0;
        for _ in 0..3_000 {
            let mut register = rng.register();
            register.ict.legal_entities = [LEI, OTHER_LEI]
                .iter()
                .map(|lei| tumult_lake::IctLegalEntity {
                    lei: (*lei).to_string(),
                    name: "Bank".to_string(),
                    country: None,
                    entity_type: None,
                    competent_authority: None,
                    profile: "full".to_string(),
                    flags: Vec::new(),
                    feeds: Vec::new(),
                    registry_signed_by: None,
                    registry_signed_at: None,
                })
                .collect();
            let export = match export(&register, None) {
                Err(faults) => {
                    assert!(!faults.is_empty(), "{register:?}");
                    continue;
                }
                Ok(export) => export,
            };
            let active = register.ict.functions.iter().filter(|f| f.active).count();
            let records = records(&export.csv());
            assert_eq!(records.len(), active + 1, "{register:?}");
            for record in &records[1..] {
                written += 1;
                assert_eq!(record.len(), B0601_COLUMNS.len(), "{record:?}");
                assert!(is_roi_code(&record[0]), "{record:?}");
                assert!(activities.contains(record[1].as_str()), "{record:?}");
                assert!(!record[2].trim().is_empty(), "{record:?}");
                assert!(lei_is_valid(&record[3]), "{record:?}");
                assert!(criticality.contains(&record[4].as_str()), "{record:?}");
                assert!(record[5].chars().count() <= REASONS_MAX, "{record:?}");
                assert_eq!(
                    record[4] == Criticality::NotAssessed.code(),
                    record[6] == NOT_ASSESSED,
                    "{record:?}"
                );
                assert!(parse_day(&record[6]).is_some(), "{record:?}");
                assert!(record[7].parse::<u64>().is_ok(), "{record:?}");
                assert!(record[8].parse::<u64>().is_ok(), "{record:?}");
                assert!(impacts.contains(&record[9].as_str()), "{record:?}");
            }
        }
        assert!(written > 300, "only {written} rows were written");
    }
}
