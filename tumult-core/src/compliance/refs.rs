//! One form for a DORA requirement id.
//!
//! The id of the requirement registry is the one form. It is written from
//! the cite of the row, one dot segment per part of the cite:
//! `dora.art24.6` for Art. 24(6), `dora.art11.6.a` for Art. 11(6)(a),
//! `dora.art12.3.sub2` for the second subparagraph of Art. 12(3), and
//! `rts1774.art25` for Art. 25 of the RTS 2024/1774. `dora.art24` is an
//! article the registry has rows of.
//!
//! Records, journals, game days and org files written before name the
//! same requirement in other forms: an older row id ([`OLD_IDS`], such as
//! `dora.art11.6a`), `DORA Art. 24(6)` (the citation text the Star Map
//! read), `DORA-Art24` (the run block of the docs) and a bare `Art. 24`
//! under a mapping that lists DORA. [`requirement_id`] reads all of them
//! and gives the registry id of the same row, so the score, the Star Map
//! and a run's regulatory block agree on what a reference names. A stored
//! text is never rewritten.
//!
//! On write, [`check_reference`] (a manual record) and
//! [`check_run_requirement`] (an experiment file) refuse a DORA reference
//! the registry does not know. The hint names the row or the article the
//! reference is read as, never another row. A reference to another
//! framework (`ISO 27001 A.5.30`) is outside the registry and is kept as
//! written.

use std::fmt;

use super::citations::{Citation, CITATIONS};
use super::framework::ComplianceFramework;
use super::requirements::{requirement, ARTICLES, REQUIREMENTS};

/// Registry ids of DORA articles start with this.
const DORA_ID: &str = "dora.art";
/// Registry ids of the RTS 2024/1774 rows start with this.
const RTS_ID: &str = "rts1774.art";
/// The skeleton of the RTS 2024/1774 label, as in `RTS 2024/1774 Art. 25`.
const RTS_LABEL: &str = "rts20241774";

/// Row ids of earlier registry versions, each with the id of the same row
/// today. `dora.art11.6` is here because `DORA Art. 11(6)` named the
/// switchover row before the row had its own subparagraph cite.
pub const OLD_IDS: &[(&str, &str)] = &[
    ("dora.art10.1.spof", "dora.art10.1"),
    ("dora.art11.6a", "dora.art11.6.a"),
    ("dora.art11.6b", "dora.art11.6.b"),
    ("dora.art11.6.switchover", "dora.art11.6.sub2"),
    ("dora.art11.6", "dora.art11.6.sub2"),
    ("dora.art12.3.ccp", "dora.art12.3.sub2"),
];

/// A DORA reference the registry does not know, with the registry id
/// nearest to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownRequirement {
    /// The reference as it was written.
    pub reference: String,
    /// The nearest registry id, when one is near enough to name.
    pub suggestion: Option<String>,
}

impl fmt::Display for UnknownRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "'{}' is not a requirement id of the DORA registry",
            self.reference
        )?;
        match &self.suggestion {
            Some(id) => write!(f, "; did you mean '{id}'?"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for UnknownRequirement {}

/// What a written reference names.
enum Parsed {
    /// A reference in the registry form, lower case.
    Registry(String),
    /// A DORA reference in another form: the skeleton after `DORA`, such as
    /// `art24(6)`.
    Dora(String),
    /// An RTS 2024/1774 reference: the skeleton after its label, such as
    /// `art25`.
    Rts(String),
    /// A reference to another framework of the citation catalogue.
    Other,
    /// No framework named: the skeleton of the whole reference.
    Bare(String),
}

/// The comparison skeleton of a reference: lower case, letters, digits and
/// brackets only. `DORA Art. 24(6)` and `dora-art24(6)` both give
/// `doraart24(6)`.
fn skeleton(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '(' | ')'))
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The skeletons of the labels of the frameworks other than DORA, as in
/// `NIS2`, `PCI-DSS`, `ISO 27001` or `ISO/IEC 27001`.
fn other_labels() -> impl Iterator<Item = String> {
    ComplianceFramework::ALL
        .into_iter()
        .filter(|f| *f != ComplianceFramework::Dora)
        .flat_map(|f| {
            let report = skeleton(f.as_report_str());
            let iec = report.strip_prefix("iso").map(|n| format!("isoiec{n}"));
            [Some(skeleton(f.name())), Some(report), iec]
        })
        .flatten()
}

fn parse(reference: &str) -> Parsed {
    let lower = reference.trim().to_ascii_lowercase();
    if lower.starts_with(DORA_ID) || lower.starts_with(RTS_ID) {
        return Parsed::Registry(lower);
    }
    let skel = skeleton(reference);
    if let Some(rest) = skel.strip_prefix(RTS_LABEL) {
        return Parsed::Rts(rest.to_owned());
    }
    if let Some(rest) = skel.strip_prefix("dora") {
        return Parsed::Dora(rest.to_owned());
    }
    if other_labels().any(|label| skel.starts_with(&label)) {
        return Parsed::Other;
    }
    Parsed::Bare(skel)
}

/// The keys of the DORA articles of the registry: `5`, `6`, `9`, …
fn dora_articles() -> impl Iterator<Item = &'static str> {
    ARTICLES
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| key.chars().all(|c| c.is_ascii_digit()))
}

/// Every id the registry knows today: its rows in registry order, then
/// its DORA articles. The old ids are not in it.
fn known_ids() -> impl Iterator<Item = String> {
    REQUIREMENTS
        .iter()
        .map(|r| r.id.to_owned())
        .chain(dora_articles().map(|key| format!("{DORA_ID}{key}")))
}

/// The registry id an id in the registry form names: a row, a row under
/// an old id ([`OLD_IDS`]) or a DORA article of the registry.
fn canonical(id: &str) -> Option<String> {
    if let Some(row) = REQUIREMENTS.iter().find(|r| r.id == id) {
        return Some(row.id.to_owned());
    }
    if let Some((_, now)) = OLD_IDS.iter().find(|(old, _)| *old == id) {
        return Some((*now).to_owned());
    }
    let article = id.strip_prefix(DORA_ID)?;
    dora_articles()
        .find(|key| *key == article)
        .map(|key| format!("{DORA_ID}{key}"))
}

/// A DORA skeleton such as `art24(6)` in the registry form,
/// `dora.art24.6`.
fn dora_dotted(rest: &str) -> String {
    let rest = rest.strip_prefix("art").unwrap_or(rest);
    format!("{DORA_ID}{}", rest.replace('(', ".").replace(')', ""))
}

/// The registry id of a DORA citation skeleton such as `art24(6)`: the
/// row with that citation, else what its registry form names (a row, an
/// old id or an article).
fn dora_exact(rest: &str) -> Option<String> {
    let row = REQUIREMENTS
        .iter()
        .filter(|r| r.id.starts_with(DORA_ID))
        .find(|r| skeleton(r.cite) == rest);
    if let Some(row) = row {
        return Some(row.id.to_owned());
    }
    // `DORA-25` names no article: an article is always written `Art.`.
    rest.starts_with("art")
        .then(|| canonical(&dora_dotted(rest)))
        .flatten()
}

/// The article of the registry a DORA skeleton such as `art24(2)` falls
/// under, for a paragraph the registry has no row of.
fn dora_article_of(rest: &str) -> Option<String> {
    let digits: String = rest
        .strip_prefix("art")?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    dora_articles()
        .find(|key| *key == digits)
        .map(|key| format!("{DORA_ID}{key}"))
}

/// The article of a registry id such as `dora.art24.2`.
fn registry_article_of(id: &str) -> Option<String> {
    let rest = id.strip_prefix(DORA_ID)?;
    dora_article_of(&format!("art{rest}"))
}

fn rts_exact(rest: &str) -> Option<String> {
    let want = format!("{RTS_LABEL}{rest}");
    REQUIREMENTS
        .iter()
        .find(|r| r.id.starts_with(RTS_ID) && skeleton(r.cite) == want)
        .map(|r| r.id.to_owned())
}

/// The registry id a DORA reference names exactly; `None` for anything
/// else, also for a reference to a paragraph the registry has no row of.
fn exact(parsed: &Parsed) -> Option<String> {
    match parsed {
        Parsed::Registry(id) => canonical(id),
        Parsed::Dora(rest) => dora_exact(rest),
        Parsed::Rts(rest) => rts_exact(rest),
        Parsed::Other | Parsed::Bare(_) => None,
    }
}

/// The registry id a DORA reference names, in any form Tumult has read:
/// the registry form, an old row id (`dora.art11.6a`), the citation text
/// (`DORA Art. 24(6)`, `RTS 2024/1774 Art. 25`) and the run block form
/// (`DORA-Art24`). A paragraph the registry has no row of reads as its
/// article, so an old record still shows on the Star Map. `None` for a
/// reference to another framework, a reference with no framework, and a
/// DORA article the registry does not hold.
///
/// This is the one mapping the score, the Star Map and the readers of a
/// run's regulatory block use.
#[must_use]
pub fn requirement_id(reference: &str) -> Option<String> {
    let parsed = parse(reference);
    if let Some(id) = exact(&parsed) {
        return Some(id);
    }
    match parsed {
        Parsed::Registry(id) => registry_article_of(&id),
        Parsed::Dora(rest) => dora_article_of(&rest),
        Parsed::Rts(_) | Parsed::Other | Parsed::Bare(_) => None,
    }
}

/// The article key of the registry ([`ARTICLES`]) a reference falls
/// under, in any form: the key itself (`24`, `rts1774`), an article or
/// row id in the registry form or an old one, the citation text
/// (`DORA Art. 24`, `RTS 2024/1774 Art. 25`), the run block form
/// (`DORA-Art24`) and a bare `Art. 24`. `None` when the registry has no
/// such article.
#[must_use]
pub fn article_key(reference: &str) -> Option<&'static str> {
    let trimmed = reference.trim();
    let key = ARTICLES
        .iter()
        .map(|(key, _)| *key)
        .find(|key| key.eq_ignore_ascii_case(trimmed));
    if key.is_some() {
        return key;
    }
    let id = match parse(trimmed) {
        Parsed::Bare(_) => requirement_id(&format!("DORA {trimmed}")),
        _ => requirement_id(trimmed),
    }?;
    if let Some(row) = REQUIREMENTS.iter().find(|r| r.id == id) {
        return Some(row.article);
    }
    let number = id.strip_prefix(DORA_ID)?;
    dora_articles().find(|key| *key == number)
}

/// Whether a framework label of a regulatory block names DORA.
fn names_dora(framework: &str) -> bool {
    skeleton(framework) == "dora"
}

/// A bare id of a run block (`Art. 25`) as the DORA reference it is when
/// the block lists DORA.
fn under_dora(frameworks: &[String], id: &str) -> Option<String> {
    frameworks
        .iter()
        .any(|f| names_dora(f))
        .then(|| format!("DORA {id}"))
}

/// The registry id a requirement of a run's regulatory block names: a
/// DORA reference in any form, or a bare id such as `Art. 25` when the
/// block lists DORA among its frameworks. `None` when it names no DORA
/// requirement the registry holds.
#[must_use]
pub fn run_requirement_id(frameworks: &[String], id: &str) -> Option<String> {
    if let Some(found) = requirement_id(id) {
        return Some(found);
    }
    if !matches!(parse(id), Parsed::Bare(_)) {
        return None;
    }
    requirement_id(&under_dora(frameworks, id)?)
}

/// The edit distance of two ids, in characters.
pub(super) fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ca != *cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// The registry form a reference would have: `DORA Art. 24(2)` and a bare
/// `Art. 24(2)` give `dora.art24.2`.
fn as_registry_form(parsed: &Parsed) -> String {
    match parsed {
        Parsed::Registry(id) => id.clone(),
        Parsed::Rts(rest) => format!("rts1774.{}", rest.replace('(', ".").replace(')', "")),
        Parsed::Dora(rest) | Parsed::Bare(rest) => dora_dotted(rest),
        Parsed::Other => String::new(),
    }
}

/// The length of the text two ids start with.
pub(super) fn shared_start(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// The hint for a reference the registry does not know, so it never
/// names another row: the row the reference names once `-` and `_` read
/// as dots (`dora.art24-6` is `dora.art24.6`), else the article it falls
/// under (`dora.art24.2` is `dora.art24`), else the known id nearest to
/// it. On a tie, the nearest is the one that starts with more of it, then
/// the first in registry order.
fn nearest(parsed: &Parsed) -> Option<String> {
    let want = as_registry_form(parsed);
    if let Some(id) = canonical(&want.replace(['-', '_'], ".")) {
        return Some(id);
    }
    if let Some(article) = registry_article_of(&want) {
        return Some(article);
    }
    known_ids().min_by_key(|id| {
        (
            distance(&want, id),
            std::cmp::Reverse(shared_start(&want, id)),
        )
    })
}

fn unknown(reference: &str, parsed: &Parsed) -> UnknownRequirement {
    UnknownRequirement {
        reference: reference.trim().to_owned(),
        suggestion: nearest(parsed),
    }
}

/// The write check of one framework reference of a manual record. A DORA
/// reference must name a registry row or article exactly, in the registry
/// form, an old row id or a form [`requirement_id`] reads. A reference
/// that names another framework of the citation catalogue is outside the
/// registry and passes. Anything else is refused.
///
/// # Errors
///
/// [`UnknownRequirement`] with the id the reference is read as, for a
/// DORA reference the registry does not know and for a reference that
/// names no framework (such as a bare `Art. 24(6)`).
pub fn check_reference(reference: &str) -> Result<(), UnknownRequirement> {
    let parsed = parse(reference);
    if matches!(parsed, Parsed::Other) || exact(&parsed).is_some() {
        return Ok(());
    }
    Err(unknown(reference, &parsed))
}

/// The write check of one requirement id of a run's regulatory block. A
/// DORA reference in any form must name a registry row or article
/// exactly. A bare id (`Art. 25`) is checked as DORA when DORA is the only
/// framework the block lists; with other frameworks listed it may be one
/// of theirs, and it passes.
///
/// # Errors
///
/// [`UnknownRequirement`] with the id the reference is read as.
pub fn check_run_requirement(frameworks: &[String], id: &str) -> Result<(), UnknownRequirement> {
    let parsed = parse(id);
    let dora_only = !frameworks.is_empty() && frameworks.iter().all(|f| names_dora(f));
    let checked = match &parsed {
        Parsed::Other => return Ok(()),
        Parsed::Bare(_) if !dora_only => return Ok(()),
        Parsed::Bare(rest) => exact(&Parsed::Dora(rest.clone())),
        _ => exact(&parsed),
    };
    match checked {
        Some(_) => Ok(()),
        None => Err(unknown(id, &parsed)),
    }
}

/// The DORA citation of the catalogue whose control id is `control`.
fn dora_citation(control: &str) -> Option<&'static Citation> {
    CITATIONS
        .iter()
        .find(|c| c.framework == ComplianceFramework::Dora && c.control_id == control)
}

/// The citation of the Star Map article a registry id falls under: the
/// citation of the row's own paragraph when the catalogue has one
/// (`dora.art24.6` is `Art. 24(6)`), else the one of its article
/// (`dora.art25.1` is `Art. 25`). An old row id reads as its row. `None`
/// when the catalogue has neither.
#[must_use]
pub fn citation_of(id: &str) -> Option<&'static Citation> {
    if let Some(row) = requirement(id) {
        return dora_citation(row.cite).or_else(|| dora_citation(&format!("Art. {}", row.article)));
    }
    let article = id.strip_prefix(DORA_ID)?;
    dora_citation(&format!("Art. {article}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registry_id_names_itself() {
        for id in ["dora.art24.6", "dora.art11.6.a", "dora.art11.6.sub2"] {
            assert_eq!(requirement_id(id).as_deref(), Some(id));
        }
        assert_eq!(
            requirement_id(" DORA.ART24.6 ").as_deref(),
            Some("dora.art24.6")
        );
        assert_eq!(
            requirement_id("rts1774.art25").as_deref(),
            Some("rts1774.art25")
        );
        assert_eq!(requirement_id("dora.art24").as_deref(), Some("dora.art24"));
    }

    #[test]
    fn the_old_forms_read_as_the_registry_id() {
        for (old, id) in [
            ("DORA Art. 24(6)", "dora.art24.6"),
            ("DORA Art. 5(2)", "dora.art5.2"),
            ("DORA Art. 11(6)(a)", "dora.art11.6.a"),
            ("DORA Art. 16(1)(f)", "dora.art16.1.f"),
            ("DORA Art. 12(3)", "dora.art12.3"),
            ("DORA Art. 25", "dora.art25"),
            ("DORA-Art24", "dora.art24"),
            ("dora art 12(1)", "dora.art12.1"),
            ("RTS 2024/1774 Art. 25", "rts1774.art25"),
            ("RTS 2024/1774 Art. 40", "rts1774.art40"),
        ] {
            assert_eq!(requirement_id(old).as_deref(), Some(id), "{old}");
        }
        assert_eq!(requirement_id("RTS 2024/1774 Art. 99"), None);
    }

    /// Every id form a stored record, a journal, a game day or an org file
    /// may hold reads as the same row it named when it was written.
    #[test]
    fn every_old_id_reads_as_the_row_it_named() {
        for (old, id) in [
            ("dora.art10.1.spof", "dora.art10.1"),
            ("dora.art11.6a", "dora.art11.6.a"),
            ("dora.art11.6b", "dora.art11.6.b"),
            ("dora.art11.6.switchover", "dora.art11.6.sub2"),
            ("dora.art12.3.ccp", "dora.art12.3.sub2"),
            ("DORA Art. 11(6)", "dora.art11.6.sub2"),
            ("dora.art11.6", "dora.art11.6.sub2"),
            ("DORA Art. 10(1)", "dora.art10.1"),
            ("DORA Art. 11(6)(a)", "dora.art11.6.a"),
            ("DORA Art. 12(3)", "dora.art12.3"),
            ("DORA Art. 12(3), second subparagraph", "dora.art12.3.sub2"),
        ] {
            assert_eq!(requirement_id(old).as_deref(), Some(id), "{old}");
            assert_eq!(check_reference(old), Ok(()), "{old}");
        }
    }

    /// The hint names the row or the article the reference is read as,
    /// never another row.
    #[test]
    fn a_wrong_id_gets_a_hint_to_the_id_it_reads_as() {
        for (wrong, hint) in [
            ("dora.art24.2", "dora.art24"),
            ("dora.art11.6.c", "dora.art11"),
            ("dora.art10.1-spof", "dora.art10.1"),
            ("dora.art11_6_a", "dora.art11.6.a"),
        ] {
            let err = check_reference(wrong).unwrap_err();
            assert_eq!(err.suggestion.as_deref(), Some(hint), "{wrong}");
        }
    }

    #[test]
    fn an_article_key_is_read_from_every_form_of_it() {
        for (reference, key) in [
            ("24", "24"),
            ("dora.art24", "24"),
            ("DORA.ART24", "24"),
            ("dora.art24.6", "24"),
            ("art24", "24"),
            ("Art. 24", "24"),
            ("Art.12", "12"),
            ("DORA Art. 24", "24"),
            ("DORA-Art24", "24"),
            ("dora.art11.6a", "11"),
            ("rts1774", "rts1774"),
            ("rts1774.art25", "rts1774"),
            ("RTS 2024/1774 Art. 40", "rts1774"),
        ] {
            assert_eq!(article_key(reference), Some(key), "{reference}");
        }
        for unknown in ["99", "dora.art99", "Art. 7", "ISO 27001 A.5.30", ""] {
            assert_eq!(article_key(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn the_edit_distance_counts_each_character_added_removed_or_changed() {
        assert_eq!(distance("abc", ""), 3);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("dora.art24.7", "dora.art24.1"), 1);
        assert_eq!(distance("dora.art24", "dora.art24"), 0);
    }

    #[test]
    fn a_paragraph_the_registry_has_no_row_of_reads_as_its_article() {
        assert_eq!(
            requirement_id("DORA Art. 24(2)").as_deref(),
            Some("dora.art24")
        );
        assert_eq!(
            requirement_id("dora.art24.2").as_deref(),
            Some("dora.art24")
        );
        assert_eq!(requirement_id("DORA Art. 99"), None);
    }

    #[test]
    fn another_framework_or_no_framework_names_no_registry_id() {
        for reference in ["ISO 27001 A.5.30", "NIS2 Art. 21(2)(c)", "Art. 24(6)", ""] {
            assert_eq!(requirement_id(reference), None, "{reference}");
        }
    }

    #[test]
    fn a_bare_id_of_a_run_block_is_dora_when_the_block_lists_dora() {
        let dora = vec!["DORA".to_owned(), "NIS2".to_owned()];
        let nis2 = vec!["NIS2".to_owned()];
        assert_eq!(
            run_requirement_id(&dora, "Art. 25").as_deref(),
            Some("dora.art25")
        );
        assert_eq!(
            run_requirement_id(&dora, "Art. 12(1)").as_deref(),
            Some("dora.art12.1")
        );
        assert_eq!(run_requirement_id(&nis2, "Art. 25"), None);
        assert_eq!(
            run_requirement_id(&nis2, "dora.art25.1").as_deref(),
            Some("dora.art25.1")
        );
        assert_eq!(run_requirement_id(&dora, "Art. 21(2)(c)"), None);
    }

    #[test]
    fn a_manual_reference_passes_when_the_registry_or_another_framework_knows_it() {
        for reference in [
            "dora.art24.6",
            "dora.art24",
            "DORA Art. 24(6)",
            "RTS 2024/1774 Art. 40",
            "ISO 27001 A.5.30",
            "ISO/IEC 27001 A.8.13",
            "NIS2 Art. 21(2)(c)",
            "PCI-DSS Req. 12.10.2",
        ] {
            assert_eq!(check_reference(reference), Ok(()), "{reference}");
        }
    }

    #[test]
    fn an_unknown_manual_reference_is_refused_with_the_id_it_reads_as() {
        for (typo, nearest) in [
            ("dora.art24.7", "dora.art24"),
            ("dora.art12.9", "dora.art12"),
            ("dora.art24-6", "dora.art24.6"),
            ("DORA Art. 24(2)", "dora.art24"),
            ("DORA Art. 99", "dora.art9"),
            ("Art. 24(6)", "dora.art24.6"),
        ] {
            let err = check_reference(typo).unwrap_err();
            assert_eq!(err.reference, typo);
            assert_eq!(err.suggestion.as_deref(), Some(nearest), "{typo}");
        }
        assert_eq!(
            check_reference("dora.art24.7").unwrap_err().to_string(),
            "'dora.art24.7' is not a requirement id of the DORA registry; \
             did you mean 'dora.art24'?"
        );
    }

    #[test]
    fn a_run_block_id_is_checked_as_dora_when_it_is_dora() {
        let dora = vec!["DORA".to_owned()];
        let both = vec!["DORA".to_owned(), "NIS2".to_owned()];
        let nis2 = vec!["NIS2".to_owned()];
        for ok in [
            "Art. 11",
            "Art. 25",
            "Art. 24(6)",
            "DORA-Art24",
            "dora.art12.1",
        ] {
            assert_eq!(check_run_requirement(&dora, ok), Ok(()), "{ok}");
        }
        let err = check_run_requirement(&dora, "Art. 99").unwrap_err();
        assert_eq!(err.suggestion.as_deref(), Some("dora.art9"));
        let err = check_run_requirement(&nis2, "dora.art24.7").unwrap_err();
        assert_eq!(err.suggestion.as_deref(), Some("dora.art24"));
        assert_eq!(check_run_requirement(&both, "Art. 21(2)(c)"), Ok(()));
        assert_eq!(check_run_requirement(&dora, "NIS2 Art. 21(2)(c)"), Ok(()));
        assert_eq!(check_run_requirement(&nis2, "Art. 21(2)(c)"), Ok(()));
        assert!(check_run_requirement(&both, "DORA Art. 99").is_err());
    }

    #[test]
    fn a_registry_id_falls_under_the_star_map_article_of_its_paragraph_or_article() {
        let control = |id: &str| citation_of(id).map(|c| c.control_id);
        assert_eq!(control("dora.art24.6"), Some("Art. 24(6)"));
        assert_eq!(control("dora.art25.1"), Some("Art. 25"));
        assert_eq!(control("dora.art11.6.a"), Some("Art. 11"));
        assert_eq!(control("dora.art11.6a"), Some("Art. 11"));
        assert_eq!(control("dora.art12"), Some("Art. 12"));
        assert_eq!(control("dora.art5.2"), None);
        assert_eq!(control("rts1774.art25"), None);
    }

    /// The requirement table is the one DORA source. Every DORA citation
    /// of the catalogue names a row or an article of it.
    #[test]
    fn every_dora_citation_names_a_row_or_an_article_of_the_table() {
        let dora = CITATIONS
            .iter()
            .filter(|c| c.framework == ComplianceFramework::Dora);
        for citation in dora {
            let reference = format!("DORA {}", citation.control_id);
            let id = requirement_id(&reference);
            assert!(
                id.as_deref().is_some_and(|id| canonical(id).is_some()),
                "{reference} names {id:?}"
            );
            assert_eq!(check_reference(&reference), Ok(()), "{reference}");
        }
    }

    /// Every old id names a row of the table today, and none is an id of
    /// the table itself.
    #[test]
    fn every_old_id_names_a_row_of_today_and_is_not_one() {
        for (old, now) in OLD_IDS {
            assert!(requirement(now).is_some_and(|r| r.id == *now), "{now}");
            assert!(REQUIREMENTS.iter().all(|r| r.id != *old), "{old}");
        }
    }

    /// The paragraph table of `dora_refs` holds every paragraph a row of
    /// a listed article cites.
    #[test]
    fn every_row_of_a_listed_article_cites_a_paragraph_of_the_paragraph_table() {
        for row in REQUIREMENTS.iter().filter(|r| r.id.starts_with(DORA_ID)) {
            let number: u32 = row.article.parse().expect("a DORA article is a number");
            if super::super::dora_paragraph_count(number).is_none() {
                continue;
            }
            let paragraph = row.cite.split(", ").next().unwrap_or(row.cite);
            let paragraph = match paragraph.match_indices('(').nth(1) {
                Some((at, _)) => &paragraph[..at],
                None => paragraph,
            };
            let reference = format!("DORA {paragraph}");
            assert!(super::super::dora_ref_exists(&reference), "{reference}");
        }
    }

    /// Every plan scenario is scored on rows of the table.
    #[test]
    fn every_scenario_names_rows_of_the_table() {
        for scenario in super::super::SCENARIOS {
            for row in scenario.rows {
                assert!(
                    REQUIREMENTS.iter().any(|r| r.id == *row),
                    "{}: {row}",
                    scenario.id
                );
            }
        }
    }
}
