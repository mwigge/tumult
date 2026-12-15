//! The checks that keep the function register within the register of
//! information: each licensed activity and impact in its EBA list, reasons
//! no longer than the ITS takes, one function per name and activity, and
//! a declared RoI code that names one function.
//!
//! `tumult org check` and `POST /api/org` run them. The daemon still reads
//! a stored file that fails one, as it does a file with an unknown declared
//! row. A retired function is not in the register of information, so the
//! checks skip it.

use std::collections::{BTreeMap, BTreeSet};

use tumult_lake::{IctFunction, IctLegalEntity};

use super::codes::{self, Impact, Member};
use crate::dora::register::{Register, UNSPECIFIED_ACTIVITY};

/// The most characters `B_06.01` column `c0060` (reasons) takes: the ITS
/// limit.
pub const REASONS_MAX: usize = 300;
/// The length of the reasons column in the EBA data model. A tool may cut
/// a longer text.
pub const REASONS_MODEL: usize = 255;

/// Check `register` against the register of information. Returns the
/// warnings, in the order of the file.
///
/// # Errors
/// Returns the first fault, as a message that names the function.
pub fn register(register: &Register) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    let types = entity_types(&register.ict.legal_entities, &mut warnings);
    let active: Vec<&IctFunction> = register.ict.functions.iter().filter(|f| f.active).collect();
    let mut seen = BTreeSet::new();
    for row in &active {
        if seen.insert(row.function_id.as_str()) {
            check_impact(row)?;
            check_reasons(row, &mut warnings)?;
        }
        check_activity(row, types.get(row.lei.as_str()).copied(), &mut warnings)?;
    }
    check_names(&active)?;
    check_roi_codes(&active, &register.roi_codes)?;
    Ok(warnings)
}

/// The EBA type of each legal entity that names one, by LEI. A type the
/// EBA list does not have is a warning.
fn entity_types<'a>(
    entities: &'a [IctLegalEntity],
    warnings: &mut Vec<String>,
) -> BTreeMap<&'a str, &'static Member> {
    let mut types = BTreeMap::new();
    for entity in entities {
        let Some(value) = entity.entity_type.as_deref() else {
            continue;
        };
        let Some(member) = codes::entity_type(value) else {
            warnings.push(format!(
                "legal entity '{}': entity type '{value}' is not an EBA type of entity (an \
                 eba_CT code or its label), so its licensed activities are not checked \
                 against Annex II",
                entity.lei
            ));
            continue;
        };
        types.insert(entity.lei.as_str(), member);
    }
    types
}

/// The activity of a row is in the EBA list, and Annex II lists it for the
/// type of the legal entity when that type is known.
fn check_activity(
    row: &IctFunction,
    entity_type: Option<&Member>,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    if row.licensed_activity == UNSPECIFIED_ACTIVITY {
        return Ok(());
    }
    let Some(activity) = codes::activity(&row.licensed_activity) else {
        return Err(format!(
            "function '{}': licensed activity '{}' is not in the EBA list; name it by its \
             eba_TA code, such as eba_TA:x28, or as payment-services or supporting-function",
            row.function_id, row.licensed_activity
        ));
    };
    let Some(entity_type) = entity_type else {
        return Ok(());
    };
    if !activity.is_listed_for(entity_type.code) {
        warnings.push(format!(
            "function '{}': licensed activity {} ({}) is not in Annex II for {} ({}), the \
             type of legal entity '{}'",
            row.function_id,
            activity.code,
            activity.label,
            entity_type.label,
            entity_type.code,
            row.lei
        ));
    }
    Ok(())
}

fn check_impact(row: &IctFunction) -> Result<(), String> {
    let Some(word) = row.impact.as_deref() else {
        return Ok(());
    };
    if Impact::from_word(word).is_some() {
        return Ok(());
    }
    let words: Vec<&str> = Impact::ALL.iter().map(|impact| impact.word()).collect();
    Err(format!(
        "function '{}': unknown impact '{word}' ({})",
        row.function_id,
        words.join("|")
    ))
}

/// Reasons are counted in characters, not bytes.
fn check_reasons(row: &IctFunction, warnings: &mut Vec<String>) -> Result<(), String> {
    let Some(reasons) = row.reasons.as_deref() else {
        return Ok(());
    };
    let length = reasons.chars().count();
    if length > REASONS_MAX {
        return Err(format!(
            "function '{}': reasons has {length} characters; the register of information \
             takes {REASONS_MAX} at most",
            row.function_id
        ));
    }
    if length > REASONS_MODEL {
        warnings.push(format!(
            "function '{}': reasons has {length} characters; the EBA data model keeps \
             {REASONS_MODEL}, so a tool may cut the text",
            row.function_id
        ));
    }
    Ok(())
}

/// The register of information keys a function by its legal entity,
/// licensed activity and name. A short name and its code are one
/// activity.
fn check_names(active: &[&IctFunction]) -> Result<(), String> {
    let mut seen: BTreeMap<(&str, &str, &str), &str> = BTreeMap::new();
    for row in active {
        let Some(activity) = codes::activity(&row.licensed_activity) else {
            continue;
        };
        let key = (row.lei.as_str(), activity.code, row.name.as_str());
        let Some(first) = seen.insert(key, row.function_id.as_str()) else {
            continue;
        };
        if first == row.function_id {
            return Err(format!(
                "function '{first}': licensed activity {} is listed twice, under two names",
                activity.code
            ));
        }
        return Err(format!(
            "functions '{first}' and '{}' of legal entity '{}' have the same name '{}' and \
             licensed activity {}; the register of information needs a name per function \
             and activity",
            row.function_id, row.lei, row.name, activity.code
        ));
    }
    Ok(())
}

/// A declared RoI code is `F` and a number, names one row, and is taken
/// once per legal entity.
fn check_roi_codes(
    active: &[&IctFunction],
    declared: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut taken: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for row in active {
        let Some(code) = declared.get(&row.function_id) else {
            continue;
        };
        if !is_roi_code(code) {
            return Err(format!(
                "function '{}': roi_code '{code}' is not F and a number, such as F1",
                row.function_id
            ));
        }
        let rows = active
            .iter()
            .filter(|f| f.function_id == row.function_id)
            .count();
        if rows > 1 {
            return Err(format!(
                "function '{}': a roi_code names one licensed activity, and the function \
                 lists {rows}",
                row.function_id
            ));
        }
        let key = (row.lei.as_str(), code.as_str());
        if let Some(first) = taken.insert(key, row.function_id.as_str()) {
            return Err(format!(
                "roi_code '{code}' is declared twice for legal entity '{}': by '{first}' and \
                 by '{}'",
                row.lei, row.function_id
            ));
        }
    }
    Ok(())
}

/// `F` and a natural number with no leading zero: `^F[1-9][0-9]*$`.
pub(crate) fn is_roi_code(code: &str) -> bool {
    let Some(number) = code.strip_prefix('F') else {
        return false;
    };
    number.starts_with(|c: char| matches!(c, '1'..='9'))
        && number.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use crate::dora::register::{check_org_file, parse, RegisterError};

    const LEI: &str = "529900T8BM49AURSDO55";
    const OTHER_LEI: &str = "506700GE1G29325QX363";

    /// A credit institution with three functions: one with two licensed
    /// activities, one with a RoI code, and one with none.
    const ORG: &str = "\
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Bank
    entity_type: eba_CT:x12
    profile: full
functions:
  - id: cif-0042
    name: Checkout
    tier: critical
    licensed_activities: [payment-services, eba_TA:x180]
    impact: high
    reasons: customer payments
  - id: cif-0043
    name: Ledger
    tier: important
    licensed_activities: [eba_TA:x28]
    roi_code: F7
  - id: ops-0003
    tier: other
";

    fn warnings(text: &str) -> Vec<String> {
        check_org_file(text)
            .unwrap_or_else(|e| panic!("{e}\n{text}"))
            .warnings
    }

    fn fault(text: &str) -> String {
        match check_org_file(text) {
            Err(RegisterError::Invalid(message)) => message,
            other => panic!("expected a refusal, got {other:?}\n{text}"),
        }
    }

    /// `ORG` with the reasons of `cif-0042` replaced by `reasons`.
    fn with_reasons(reasons: &str) -> String {
        ORG.replace("customer payments", reasons)
    }

    #[test]
    fn a_register_within_the_eba_lists_passes_with_no_warning() {
        assert_eq!(warnings(ORG), Vec::<String>::new());
    }

    #[test]
    fn a_licensed_activity_outside_the_eba_list_is_refused() {
        let text = ORG.replace("eba_TA:x180]", "e-money]");
        assert_eq!(
            fault(&text),
            "function 'cif-0042': licensed activity 'e-money' is not in the EBA list; \
             name it by its eba_TA code, such as eba_TA:x28, or as payment-services or \
             supporting-function"
        );
    }

    /// An electronic money institution may issue e-money, but Annex II
    /// does not list payment services for it.
    #[test]
    fn an_activity_annex_ii_does_not_list_for_the_entity_type_is_a_warning() {
        let text = ORG.replace("eba_CT:x12", "Electronic money institutions");
        let not_listed = |function: &str| {
            format!(
                "function '{function}': licensed activity eba_TA:x28 (Payment services) is \
                 not in Annex II for electronic money institutions (eba_CT:x302), the type \
                 of legal entity '{LEI}'"
            )
        };
        assert_eq!(
            warnings(&text),
            [not_listed("cif-0042"), not_listed("cif-0043")]
        );
    }

    #[test]
    fn an_entity_type_outside_the_eba_list_is_a_warning_and_skips_annex_ii() {
        let text = ORG.replace("eba_CT:x12", "investment firm");
        assert_eq!(
            warnings(&text),
            [format!(
                "legal entity '{LEI}': entity type 'investment firm' is not an EBA type of \
                 entity (an eba_CT code or its label), so its licensed activities are not \
                 checked against Annex II"
            )]
        );
    }

    #[test]
    fn a_legal_entity_with_no_entity_type_is_not_checked_against_annex_ii() {
        let text = ORG.replace("    entity_type: eba_CT:x12\n", "");
        assert_eq!(warnings(&text), Vec::<String>::new());
    }

    #[test]
    fn an_impact_outside_the_closed_list_is_refused() {
        assert_eq!(
            fault(&ORG.replace("impact: high", "impact: severe")),
            "function 'cif-0042': unknown impact 'severe' (low|medium|high|not_assessed)"
        );
        for word in ["low", "medium", "high", "not_assessed"] {
            let text = ORG.replace("impact: high", &format!("impact: {word}"));
            assert_eq!(warnings(&text), Vec::<String>::new(), "{word}");
        }
    }

    /// The limit counts characters, not bytes: 300 two-byte letters pass.
    #[test]
    fn reasons_of_more_than_300_characters_are_refused() {
        assert_eq!(
            fault(&with_reasons(&"ö".repeat(301))),
            "function 'cif-0042': reasons has 301 characters; the register of information \
             takes 300 at most"
        );
        assert!(check_org_file(&with_reasons(&"ö".repeat(300))).is_ok());
    }

    #[test]
    fn reasons_of_more_than_255_characters_are_a_warning() {
        assert_eq!(
            warnings(&with_reasons(&"ö".repeat(256))),
            [
                "function 'cif-0042': reasons has 256 characters; the EBA data model keeps 255, \
              so a tool may cut the text"
            ]
        );
        assert_eq!(
            warnings(&with_reasons(&"ö".repeat(255))),
            Vec::<String>::new()
        );
    }

    /// `payment-services` is a short name of `eba_TA:x28`, so the two
    /// functions are one row of the register of information.
    #[test]
    fn two_functions_with_one_name_and_activity_under_one_lei_are_refused() {
        let text = ORG.replace("name: Ledger", "name: Checkout");
        assert_eq!(
            fault(&text),
            format!(
                "functions 'cif-0042' and 'cif-0043' of legal entity '{LEI}' have the same \
                 name 'Checkout' and licensed activity eba_TA:x28; the register of \
                 information needs a name per function and activity"
            )
        );
        let other_activity = text.replace("[eba_TA:x28]", "[supporting-function]");
        assert!(check_org_file(&other_activity).is_ok());
    }

    #[test]
    fn one_name_and_activity_under_two_legal_entities_passes() {
        let text = ORG
            .replace("name: Ledger", "name: Checkout")
            .replace(
                "functions:",
                &format!("  - {{lei: {OTHER_LEI}, name: Other, profile: full}}\nfunctions:"),
            )
            .replace("tier: critical", &format!("tier: critical\n    lei: {LEI}"))
            .replace(
                "tier: important",
                &format!("tier: important\n    lei: {OTHER_LEI}"),
            )
            .replace("tier: other", &format!("tier: other\n    lei: {LEI}"));
        assert_eq!(warnings(&text), Vec::<String>::new());
    }

    #[test]
    fn one_function_that_names_an_activity_twice_is_refused() {
        let text = ORG.replace("eba_TA:x180]", "eba_TA:x28]");
        assert_eq!(
            fault(&text),
            "function 'cif-0042': licensed activity eba_TA:x28 is listed twice, under two names"
        );
    }

    #[test]
    fn a_roi_code_is_f_and_a_number() {
        for code in ["f7", "F0", "F07", "F", "F7a", "F-7", "' F7'", "G7"] {
            let text = ORG.replace("roi_code: F7", &format!("roi_code: {code}"));
            let shown = code.trim_matches('\'');
            assert_eq!(
                fault(&text),
                format!(
                    "function 'cif-0043': roi_code '{shown}' is not F and a number, such as F1"
                ),
                "{code}"
            );
        }
        for code in ["F1", "F10", "F1234"] {
            let text = ORG.replace("roi_code: F7", &format!("roi_code: {code}"));
            assert_eq!(warnings(&text), Vec::<String>::new(), "{code}");
        }
    }

    #[test]
    fn a_roi_code_is_declared_once_per_legal_entity() {
        let twice = ORG.replace("tier: other", "tier: other\n    roi_code: F7");
        assert_eq!(
            fault(&twice),
            format!("roi_code 'F7' is declared twice for legal entity '{LEI}': by 'cif-0043' and by 'ops-0003'")
        );
        let two_entities = twice
            .replace(
                "functions:",
                &format!("  - {{lei: {OTHER_LEI}, name: Other, profile: full}}\nfunctions:"),
            )
            .replace("tier: critical", &format!("tier: critical\n    lei: {LEI}"))
            .replace(
                "tier: important",
                &format!("tier: important\n    lei: {LEI}"),
            )
            .replace("tier: other", &format!("tier: other\n    lei: {OTHER_LEI}"));
        assert_eq!(warnings(&two_entities), Vec::<String>::new());
    }

    /// One code on two activities would be two rows with one key.
    #[test]
    fn a_roi_code_names_one_licensed_activity() {
        let text = ORG.replace("impact: high", "impact: high\n    roi_code: F1");
        assert_eq!(
            fault(&text),
            "function 'cif-0042': a roi_code names one licensed activity, and the function lists 2"
        );
    }

    /// A retired function keeps what it declared: none of it reaches the
    /// register of information.
    #[test]
    fn a_retired_function_is_not_checked() {
        let text = ORG.replace(
            "tier: other",
            "tier: other\n    retired: true\n    licensed_activities: [e-money]\n    \
             impact: severe\n    roi_code: F7",
        );
        assert_eq!(warnings(&text), Vec::<String>::new());
    }

    /// The daemon reads a stored file that fails a check: the register
    /// keeps the declared values.
    #[test]
    fn the_daemon_still_reads_a_file_that_fails_a_check() {
        let text = ORG
            .replace("eba_TA:x180]", "e-money]")
            .replace("roi_code: F7", "roi_code: f7");
        assert!(check_org_file(&text).is_err());
        let register = parse(&text).unwrap();
        assert_eq!(register.ict.functions[1].licensed_activity, "e-money");
        assert_eq!(register.roi_codes["cif-0043"], "f7");
    }

    /// The demo deployment's register is complete for the register of
    /// information: every function has an activity, an impact and the
    /// code it has there.
    #[test]
    fn the_demo_org_file_passes_with_a_roi_code_per_function_and_no_warning() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../demo/kronika/org.yaml");
        let text = std::fs::read_to_string(Path::new(path)).unwrap();
        let checked = check_org_file(&text).unwrap();
        assert_eq!(checked.warnings, Vec::<String>::new());
        let register = parse(&text).unwrap();
        assert!(register
            .ict
            .functions
            .iter()
            .all(|f| crate::dora::roi::codes::activity(&f.licensed_activity).is_some()));
        assert!(register.ict.functions.iter().all(|f| f.impact.is_some()));
        let codes: BTreeMap<&str, &str> = register
            .roi_codes
            .iter()
            .map(|(id, code)| (id.as_str(), code.as_str()))
            .collect();
        // Each legal entity numbers its own functions: Demo Firm and the lab.
        assert_eq!(
            codes,
            BTreeMap::from([
                ("cif-0001", "F1"),
                ("cif-0002", "F2"),
                ("cif-0003", "F3"),
                ("lab-0001", "F1"),
                ("lab-0002", "F2"),
                ("lab-0003", "F3"),
            ])
        );
    }
}
