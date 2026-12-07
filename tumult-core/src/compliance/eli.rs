//! Links from a registry row to the law it reads.
//!
//! [`ACTS`] lists the acts of EU law that Tumult reads: DORA, Regulation
//! (EU) 2022/2554, and the RTS and ITS that supplement it. Each act has a
//! key, a short name, its CELEX number and its ELI.
//!
//! A reference is written as a registry id: the act key, `.art` and the
//! article, then an optional `.` and the paragraph, then an optional `.`
//! and a point (one lower-case letter) or `.sub` and a subparagraph. So
//! the row `dora.art24.6` reads Art. 24(6) of DORA, `dora.art11.6.a`
//! reads Art. 11(6)(a) and `rts1774.art25` reads Art. 25 of the RTS
//! 2024/1774. An older id of a row, such as `dora.art11.6a`, is read as
//! its registry id first (see `requirement_id`).
//!
//! [`LawRef::parse`] reads a reference and gives two links:
//!
//! - [`LawRef::article_eli`]: the ELI of the article on EUR-Lex.
//! - [`LawRef::paragraph_url`]: the text of the act as published in the
//!   Official Journal, at the anchor of the paragraph. A point or a
//!   subparagraph has no anchor of its own, so it links its paragraph. A
//!   reference with no paragraph links its article.
//!
//! A reference to an act that is not in [`ACTS`], to an article or a
//! paragraph that the act does not have, or in any other form is refused
//! with an [`EliError`]. No link is guessed.

use std::fmt;

/// EUR-Lex, which serves the ELI and the text of each act.
const EUR_LEX: &str = "https://eur-lex.europa.eu";
/// The host of the canonical ELI of the Publications Office.
const ELI_HOST: &str = "http://data.europa.eu/eli";

/// One act of EU law that a reference can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Act {
    /// The key a reference starts with, such as `dora` or `rts1774`.
    pub key: &'static str,
    /// The short name, such as `DORA` or `RTS 2024/1774`.
    pub short_name: &'static str,
    /// The act and what it is about.
    pub title: &'static str,
    /// The CELEX number, such as `32022R2554`.
    pub celex: &'static str,
    /// The path of the ELI, such as `reg/2022/2554`.
    pub eli: &'static str,
    /// The number of numbered paragraphs of each article, in order: the
    /// first entry is Art. 1. An article with no numbered paragraph has 0.
    paragraphs: &'static [u8],
}

impl Act {
    /// The canonical ELI of the act, such as
    /// `http://data.europa.eu/eli/reg/2022/2554/oj`.
    #[must_use]
    pub fn eli_uri(&self) -> String {
        format!("{ELI_HOST}/{}/oj", self.eli)
    }

    /// The ELI of the act on EUR-Lex, such as
    /// `https://eur-lex.europa.eu/eli/reg/2022/2554/oj`.
    #[must_use]
    pub fn eur_lex_eli(&self) -> String {
        format!("{EUR_LEX}/eli/{}/oj", self.eli)
    }

    /// The text of the act as published in the Official Journal, in
    /// English, on EUR-Lex.
    #[must_use]
    pub fn text_url(&self) -> String {
        format!(
            "{EUR_LEX}/legal-content/EN/TXT/HTML/?uri=CELEX:{}",
            self.celex
        )
    }

    /// The number of numbered paragraphs of an article, or `None` when
    /// the act has no such article.
    fn paragraphs_of(&self, article: u32) -> Option<u32> {
        let index = usize::try_from(article).ok()?.checked_sub(1)?;
        self.paragraphs.get(index).map(|count| u32::from(*count))
    }
}

/// The acts, in order: DORA, then the acts that supplement it by date.
///
/// The paragraph counts were read on 2026-12-07 from the text of each act
/// as published in the Official Journal (the XHTML of the Publications
/// Office). They count the paragraph anchors of each article, which is
/// what a link can point to.
pub const ACTS: &[Act] = &[
    Act {
        key: "dora",
        short_name: "DORA",
        title: "Regulation (EU) 2022/2554 (digital operational resilience for the financial sector)",
        celex: "32022R2554",
        eli: "reg/2022/2554",
        paragraphs: &[
            3, 4, 0, 3, 4, 10, 0, 7, 4, 4, 11, 7, 7, 3, 0, 3, 3, 4, 8, 0, 3, 2, 0, 6, 3, 11, 3, 10,
            2, 5, 13, 9, 5, 3, 11, 3, 5, 5, 7, 4, 2, 11, 2, 2, 3, 0, 4, 2, 2, 6, 2, 2, 0, 6, 4, 2,
            6, 3, 0, 0, 0, 0, 0, 0,
        ],
    },
    Act {
        key: "rts1772",
        short_name: "RTS 2024/1772",
        title: "Delegated Regulation (EU) 2024/1772 (classification of ICT-related incidents RTS)",
        celex: "32024R1772",
        eli: "reg_del/2024/1772",
        paragraphs: &[5, 2, 2, 0, 0, 0, 4, 2, 6, 0, 0, 0, 0],
    },
    Act {
        key: "rts1773",
        short_name: "RTS 2024/1773",
        title: "Delegated Regulation (EU) 2024/1773 (policy on ICT services of third-party providers RTS)",
        celex: "32024R1773",
        eli: "reg_del/2024/1773",
        paragraphs: &[0, 0, 8, 0, 2, 4, 2, 4, 4, 0, 0],
    },
    Act {
        key: "rts1774",
        short_name: "RTS 2024/1774",
        title: "Delegated Regulation (EU) 2024/1774 (ICT risk management RTS)",
        celex: "32024R1774",
        eli: "reg_del/2024/1774",
        paragraphs: &[
            0, 2, 0, 2, 2, 5, 5, 2, 2, 4, 2, 2, 0, 2, 5, 9, 2, 2, 0, 2, 0, 0, 6, 4, 5, 4, 2, 6, 2,
            2, 4, 3, 0, 0, 0, 3, 0, 2, 2, 3, 2, 0,
        ],
    },
    Act {
        key: "its2956",
        short_name: "ITS 2024/2956",
        title: "Implementing Regulation (EU) 2024/2956 (register of information ITS)",
        celex: "32024R2956",
        eli: "reg_impl/2024/2956",
        paragraphs: &[0, 0, 6, 3, 2, 2, 0],
    },
    Act {
        key: "rts301",
        short_name: "RTS 2025/301",
        title: "Delegated Regulation (EU) 2025/301 (content and time limits of major incident reports RTS)",
        celex: "32025R0301",
        eli: "reg_del/2025/301",
        paragraphs: &[0, 0, 0, 0, 6, 0, 0],
    },
    Act {
        key: "its302",
        short_name: "ITS 2025/302",
        title: "Implementing Regulation (EU) 2025/302 (forms and templates of major incident reports ITS)",
        celex: "32025R0302",
        eli: "reg_impl/2025/302",
        paragraphs: &[5, 0, 0, 2, 0, 3, 3, 2, 0],
    },
    Act {
        key: "rts532",
        short_name: "RTS 2025/532",
        title: "Delegated Regulation (EU) 2025/532 (subcontracting of ICT services RTS)",
        celex: "32025R0532",
        eli: "reg_del/2025/532",
        paragraphs: &[0, 0, 3, 2, 4, 0, 0],
    },
    Act {
        key: "rts1190",
        short_name: "RTS 2025/1190",
        title: "Delegated Regulation (EU) 2025/1190 (threat-led penetration testing RTS)",
        celex: "32025R1190",
        eli: "reg_del/2025/1190",
        paragraphs: &[0, 3, 5, 2, 2, 2, 2, 2, 12, 6, 10, 7, 2, 2, 4, 6, 0],
    },
];

/// The act with this key.
#[must_use]
pub fn act(key: &str) -> Option<&'static Act> {
    ACTS.iter().find(|act| act.key == key)
}

/// The part of a paragraph a reference names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subdivision {
    /// A point, such as (a) in Art. 11(6)(a), written `.a`.
    Point(char),
    /// A subparagraph, such as the second subparagraph of Art. 12(3),
    /// written `.sub2`.
    Subparagraph(u32),
}

impl Subdivision {
    /// Read `a` as a point and `sub2` as a subparagraph.
    fn parse(text: &str) -> Option<Self> {
        if let Some(number) = text.strip_prefix("sub") {
            return whole_number(number).map(Self::Subparagraph);
        }
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(letter), None) if letter.is_ascii_lowercase() => Some(Self::Point(letter)),
            _ => None,
        }
    }
}

impl fmt::Display for Subdivision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Point(letter) => write!(f, "{letter}"),
            Self::Subparagraph(number) => write!(f, "sub{number}"),
        }
    }
}

/// A whole number from 1, written with no sign and no leading zero, so a
/// reference has one form.
fn whole_number(text: &str) -> Option<u32> {
    if text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Why a reference is malformed: no `art` and article after the act.
const NO_ARTICLE: &str = "the act must be followed by .art and the article number";
/// Why a reference is malformed: a number with a sign, a leading zero or
/// another character.
const BAD_NUMBER: &str =
    "an article, a paragraph or a subparagraph is a whole number from 1 with no leading zero";
/// Why a reference is malformed: the part after the paragraph.
const BAD_SUBDIVISION: &str =
    "after the paragraph comes one lower-case letter for a point, or sub and a number";
/// Why a reference is malformed: a part after the point or subparagraph.
const TOO_LONG: &str = "nothing may follow the point or the subparagraph";

/// A reference to an article of an act, and to a paragraph of it when the
/// reference names one. Only [`LawRef::parse`] makes one, so the act has
/// the article and the paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LawRef {
    act: &'static Act,
    article: u32,
    paragraph: Option<u32>,
    subdivision: Option<Subdivision>,
}

/// Why a reference has no link.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EliError {
    /// The reference names an act that is not in [`ACTS`].
    #[error("'{reference}' names no act that Tumult knows: '{key}' is not one of {keys}", keys = act_keys())]
    UnknownAct { reference: String, key: String },
    /// The reference is not written as `<act>.art<article>`, then an
    /// optional paragraph, then an optional point or subparagraph.
    #[error(
        "'{reference}' is not a reference to the law: {reason}. Write the act, \
         .art and the article, then the paragraph, then a point or sub and a \
         subparagraph, as in dora.art11.6.a or dora.art12.3.sub2"
    )]
    Malformed {
        reference: String,
        reason: &'static str,
    },
    /// The act has no article of that number.
    #[error("'{reference}' names Art. {article} of {act}, which has Art. 1 to Art. {last}")]
    NoSuchArticle {
        reference: String,
        act: &'static str,
        article: u32,
        last: usize,
    },
    /// The article has no numbered paragraph of that number.
    #[error(
        "'{reference}' names paragraph {paragraph} of Art. {article} of {act}, \
         which has {count} numbered paragraphs"
    )]
    NoSuchParagraph {
        reference: String,
        act: &'static str,
        article: u32,
        paragraph: u32,
        count: u32,
    },
}

/// The keys of [`ACTS`], for an error message.
fn act_keys() -> String {
    ACTS.iter().map(|a| a.key).collect::<Vec<_>>().join(", ")
}

impl LawRef {
    /// Read a reference such as `dora.art24.6`.
    ///
    /// # Errors
    ///
    /// [`EliError`] for an act that is not in [`ACTS`], an article or a
    /// paragraph the act does not have, or a reference in another form.
    pub fn parse(reference: &str) -> Result<Self, EliError> {
        let malformed = |reason| EliError::Malformed {
            reference: reference.to_owned(),
            reason,
        };
        let (key, rest) = reference
            .split_once('.')
            .ok_or_else(|| malformed(NO_ARTICLE))?;
        let act = act(key).ok_or_else(|| EliError::UnknownAct {
            reference: reference.to_owned(),
            key: key.to_owned(),
        })?;
        let mut parts = rest.split('.');
        let article = parts
            .next()
            .and_then(|part| part.strip_prefix("art"))
            .ok_or_else(|| malformed(NO_ARTICLE))?;
        let article = whole_number(article).ok_or_else(|| malformed(BAD_NUMBER))?;
        let paragraph = parts
            .next()
            .map(|part| whole_number(part).ok_or_else(|| malformed(BAD_NUMBER)))
            .transpose()?;
        let subdivision = parts
            .next()
            .map(|part| Subdivision::parse(part).ok_or_else(|| malformed(BAD_SUBDIVISION)))
            .transpose()?;
        if parts.next().is_some() {
            return Err(malformed(TOO_LONG));
        }
        Self {
            act,
            article,
            paragraph,
            subdivision,
        }
        .in_the_act(reference)
    }

    /// The reference, when the act has its article and paragraph.
    fn in_the_act(self, reference: &str) -> Result<Self, EliError> {
        let Some(count) = self.act.paragraphs_of(self.article) else {
            return Err(EliError::NoSuchArticle {
                reference: reference.to_owned(),
                act: self.act.short_name,
                article: self.article,
                last: self.act.paragraphs.len(),
            });
        };
        match self.paragraph {
            Some(paragraph) if paragraph > count => Err(EliError::NoSuchParagraph {
                reference: reference.to_owned(),
                act: self.act.short_name,
                article: self.article,
                paragraph,
                count,
            }),
            _ => Ok(self),
        }
    }

    /// The act.
    #[must_use]
    pub fn act(&self) -> &'static Act {
        self.act
    }

    /// The article number.
    #[must_use]
    pub fn article(&self) -> u32 {
        self.article
    }

    /// The paragraph number, when the reference names one.
    #[must_use]
    pub fn paragraph(&self) -> Option<u32> {
        self.paragraph
    }

    /// The point or subparagraph, when the reference names one.
    #[must_use]
    pub fn subdivision(&self) -> Option<Subdivision> {
        self.subdivision
    }

    /// The ELI of the article on EUR-Lex, such as
    /// `https://eur-lex.europa.eu/eli/reg/2022/2554/art_24/oj`.
    #[must_use]
    pub fn article_eli(&self) -> String {
        format!("{EUR_LEX}/eli/{}/art_{}/oj", self.act.eli, self.article)
    }

    /// The anchor of the paragraph in the text of the act, such as
    /// `024.006`, or of the article, such as `art_25`, when the reference
    /// names no paragraph.
    #[must_use]
    pub fn anchor(&self) -> String {
        match self.paragraph {
            Some(paragraph) => format!("{:03}.{paragraph:03}", self.article),
            None => format!("art_{}", self.article),
        }
    }

    /// The text of the act at the paragraph, such as
    /// `https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32022R2554#024.006`.
    #[must_use]
    pub fn paragraph_url(&self) -> String {
        format!("{}#{}", self.act.text_url(), self.anchor())
    }
}

/// The reference in the one form [`LawRef::parse`] reads.
impl fmt::Display for LawRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.art{}", self.act.key, self.article)?;
        if let Some(paragraph) = self.paragraph {
            write!(f, ".{paragraph}")?;
        }
        if let Some(subdivision) = self.subdivision {
            write!(f, ".{subdivision}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compliance::{dora_paragraph_count, REQUIREMENTS, RTS_1774_ELI};

    fn parsed(reference: &str) -> LawRef {
        LawRef::parse(reference).unwrap_or_else(|e| panic!("{reference} must parse: {e}"))
    }

    fn refused(reference: &str) -> EliError {
        match LawRef::parse(reference) {
            Ok(found) => panic!("{reference:?} must be refused, read as {found}"),
            Err(e) => e,
        }
    }

    /// A row that reads one clause of a paragraph links that paragraph:
    /// `dora.art11.6.a.change` links Art. 11(6)(a).
    #[test]
    fn every_row_of_the_catalogue_links_its_article_and_paragraph() {
        let mut linked = 0;
        for row in REQUIREMENTS {
            let found = parsed(row.law_reference());
            let act = found.act();
            assert_eq!(act.eur_lex_eli(), row.source_url(), "{}", row.id);
            assert_eq!(
                found.article_eli(),
                format!(
                    "https://eur-lex.europa.eu/eli/{}/art_{}/oj",
                    act.eli,
                    found.article()
                ),
                "{}",
                row.id
            );
            assert_eq!(
                found.paragraph_url(),
                format!("{}#{}", act.text_url(), found.anchor()),
                "{}",
                row.id
            );
            assert_eq!(found.to_string(), row.law_reference());
            linked += 1;
        }
        assert_eq!(linked, REQUIREMENTS.len());
        assert_eq!(linked, 58, "the catalogue of 2026.12.3 has 58 rows");
        let clause = parsed(
            super::super::requirement("dora.art11.6.a.change")
                .expect("the change clause row")
                .law_reference(),
        );
        assert_eq!(clause, parsed("dora.art11.6.a"));
    }

    #[test]
    fn each_row_reference_agrees_with_the_article_key_of_the_row() {
        for row in REQUIREMENTS {
            let found = parsed(row.law_reference());
            if row.article == "rts1774" {
                assert_eq!(found.act().key, "rts1774", "{}", row.id);
                continue;
            }
            assert_eq!(found.act().key, "dora", "{}", row.id);
            assert_eq!(found.article().to_string(), row.article, "{}", row.id);
        }
    }

    #[test]
    fn a_dora_paragraph_links_its_article_eli_and_its_paragraph_anchor() {
        let found = parsed("dora.art24.6");
        assert_eq!(
            found.article_eli(),
            "https://eur-lex.europa.eu/eli/reg/2022/2554/art_24/oj"
        );
        assert_eq!(found.anchor(), "024.006");
        assert_eq!(
            found.paragraph_url(),
            "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32022R2554#024.006"
        );
    }

    #[test]
    fn a_point_or_a_subparagraph_links_its_paragraph() {
        assert_eq!(
            parsed("dora.art11.6.a").paragraph_url(),
            "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32022R2554#011.006"
        );
        assert_eq!(parsed("dora.art12.3.sub2").anchor(), "012.003");
        assert_eq!(parsed("dora.art16.1.h").anchor(), "016.001");
    }

    #[test]
    fn an_rts_article_with_no_paragraph_links_the_article_anchor() {
        let found = parsed("rts1774.art26");
        assert_eq!(
            found.article_eli(),
            "https://eur-lex.europa.eu/eli/reg_del/2024/1774/art_26/oj"
        );
        assert_eq!(found.anchor(), "art_26");
        assert_eq!(
            found.paragraph_url(),
            "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32024R1774#art_26"
        );
        assert_eq!(found.act().eur_lex_eli(), RTS_1774_ELI);
    }

    #[test]
    fn a_reference_is_read_into_its_parts() {
        let point = parsed("dora.art11.6.a");
        assert_eq!(point.act().short_name, "DORA");
        assert_eq!(point.article(), 11);
        assert_eq!(point.paragraph(), Some(6));
        assert_eq!(point.subdivision(), Some(Subdivision::Point('a')));

        let sub = parsed("dora.art12.3.sub2");
        assert_eq!(sub.subdivision(), Some(Subdivision::Subparagraph(2)));

        let article = parsed("its2956.art4");
        assert_eq!(article.act().short_name, "ITS 2024/2956");
        assert_eq!(article.article(), 4);
        assert_eq!(article.paragraph(), None);
        assert_eq!(article.subdivision(), None);
    }

    /// The nine acts, with the CELEX numbers and ELIs of the research of
    /// 2026-12-07 (Cellar SPARQL, `cdm:resource_legal_eli`).
    #[test]
    fn each_act_has_its_celex_number_and_eli() {
        let want = [
            ("dora", "32022R2554", "reg/2022/2554"),
            ("rts1772", "32024R1772", "reg_del/2024/1772"),
            ("rts1773", "32024R1773", "reg_del/2024/1773"),
            ("rts1774", "32024R1774", "reg_del/2024/1774"),
            ("its2956", "32024R2956", "reg_impl/2024/2956"),
            ("rts301", "32025R0301", "reg_del/2025/301"),
            ("its302", "32025R0302", "reg_impl/2025/302"),
            ("rts532", "32025R0532", "reg_del/2025/532"),
            ("rts1190", "32025R1190", "reg_del/2025/1190"),
        ];
        assert_eq!(ACTS.len(), want.len());
        for (key, celex, eli) in want {
            let found = act(key).unwrap_or_else(|| panic!("no act {key}"));
            assert_eq!(found.key, key);
            assert_eq!(found.celex, celex, "{key}");
            assert_eq!(
                found.eli_uri(),
                format!("http://data.europa.eu/eli/{eli}/oj"),
                "{key}"
            );
            assert_eq!(
                found.eur_lex_eli(),
                format!("https://eur-lex.europa.eu/eli/{eli}/oj"),
                "{key}"
            );
            assert_eq!(
                found.text_url(),
                format!("https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:{celex}"),
                "{key}"
            );
        }
        assert_eq!(act("nis2"), None);
    }

    #[test]
    fn a_reference_to_an_act_tumult_does_not_know_is_refused() {
        for (reference, key) in [
            ("rts9999.art1", "rts9999"),
            ("DORA.art24.6", "DORA"),
            ("nis2.art21.2", "nis2"),
            (".art24", ""),
        ] {
            let err = refused(reference);
            assert_eq!(
                err,
                EliError::UnknownAct {
                    reference: reference.to_owned(),
                    key: key.to_owned(),
                }
            );
            let message = err.to_string();
            assert!(message.contains(reference), "{message}");
            assert!(
                message.contains("dora, rts1772, rts1773, rts1774, its2956"),
                "the message lists the known acts: {message}"
            );
        }
    }

    #[test]
    fn a_malformed_reference_is_refused() {
        for reference in [
            "",
            "dora",
            "dora.",
            "dora.24.6",
            "dora.article24",
            "dora.art",
            "dora.art24.",
            "dora.art24..6",
            "dora.art024",
            "dora.art0",
            "dora.art+24",
            "dora.art24.06",
            "dora.art24.6a",
            "dora.art11.6.A",
            "dora.art11.6.ab",
            "dora.art11.6.1",
            "dora.art12.3.sub",
            "dora.art12.3.sub0",
            "dora.art12.3.sub02",
            "dora.art11.6.a.i",
            "dora.art24.sub2",
            " dora.art24.6",
            "dora.art24.6 ",
            "DORA Art. 24(6)",
        ] {
            let err = refused(reference);
            assert!(
                matches!(
                    &err,
                    EliError::Malformed { .. } | EliError::UnknownAct { .. }
                ),
                "{reference:?}: {err:?}"
            );
            assert!(
                err.to_string().contains(&format!("'{reference}'")),
                "the message names the reference: {err}"
            );
        }
        assert!(matches!(
            refused("dora.art24.6a"),
            EliError::Malformed { .. }
        ));
    }

    #[test]
    fn an_article_the_act_does_not_have_is_refused() {
        assert_eq!(parsed("dora.art64").article(), 64);
        assert_eq!(
            refused("dora.art65"),
            EliError::NoSuchArticle {
                reference: "dora.art65".to_owned(),
                act: "DORA",
                article: 65,
                last: 64,
            }
        );
        assert_eq!(parsed("rts1774.art42").article(), 42);
        let err = refused("rts1774.art43");
        assert_eq!(
            err.to_string(),
            "'rts1774.art43' names Art. 43 of RTS 2024/1774, which has Art. 1 to Art. 42"
        );
    }

    #[test]
    fn a_paragraph_the_article_does_not_have_is_refused() {
        assert_eq!(parsed("dora.art24.6").paragraph(), Some(6));
        assert_eq!(
            refused("dora.art24.7"),
            EliError::NoSuchParagraph {
                reference: "dora.art24.7".to_owned(),
                act: "DORA",
                article: 24,
                paragraph: 7,
                count: 6,
            }
        );
        // Art. 3 holds the definitions and has no numbered paragraph.
        assert_eq!(parsed("dora.art3").anchor(), "art_3");
        let err = refused("dora.art3.1");
        assert_eq!(
            err.to_string(),
            "'dora.art3.1' names paragraph 1 of Art. 3 of DORA, which has 0 numbered paragraphs"
        );
    }

    /// The paragraph table of `dora_refs` holds paragraphs confirmed in
    /// the Official Journal text; each of them has a link here too.
    #[test]
    fn every_paragraph_the_dora_paragraph_table_confirms_has_a_link() {
        let mut checked = 0;
        for article in 1..=64 {
            let Some(count) = dora_paragraph_count(article) else {
                continue;
            };
            let found = parsed(&format!("dora.art{article}.{count}"));
            assert_eq!(found.anchor(), format!("{article:03}.{count:03}"));
            checked += 1;
        }
        assert_eq!(checked, 6, "the paragraph table lists six articles");
    }

    /// A seeded stream of numbers, so a failing round can be replayed.
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(self.0 >> 33).expect("31 bits fit") % n
        }

        fn number(&mut self, max: usize) -> u32 {
            u32::try_from(1 + self.below(max)).expect("a small number")
        }
    }

    const ROUNDS: usize = 600;

    /// A reference the act has, with its parts, written by hand.
    fn generated(rng: &mut Lcg) -> (String, &'static Act, u32, Option<u32>, Option<Subdivision>) {
        let act = &ACTS[rng.below(ACTS.len())];
        let article = rng.number(act.paragraphs.len());
        let text = format!("{}.art{article}", act.key);
        let count = act.paragraphs[usize::try_from(article).expect("a small number") - 1];
        if count == 0 || rng.below(4) == 0 {
            return (text, act, article, None, None);
        }
        let paragraph = rng.number(usize::from(count));
        let (subdivision, tail) = match rng.below(3) {
            0 => (None, String::new()),
            1 => {
                let letter = char::from(b'a' + u8::try_from(rng.below(26)).expect("a letter"));
                (Some(Subdivision::Point(letter)), format!(".{letter}"))
            }
            _ => {
                let sub = rng.number(12);
                (Some(Subdivision::Subparagraph(sub)), format!(".sub{sub}"))
            }
        };
        let text = format!("{text}.{paragraph}{tail}");
        (text, act, article, Some(paragraph), subdivision)
    }

    #[test]
    fn property_a_reference_parses_into_its_parts_and_formats_back_to_itself() {
        let mut rng = Lcg(0x5eed_0e11);
        for round in 0..ROUNDS {
            let (text, act, article, paragraph, subdivision) = generated(&mut rng);
            let found = LawRef::parse(&text)
                .unwrap_or_else(|e| panic!("round {round}: {text} must parse: {e}"));
            assert_eq!(found.act(), act, "round {round}: {text}");
            assert_eq!(found.article(), article, "round {round}: {text}");
            assert_eq!(found.paragraph(), paragraph, "round {round}: {text}");
            assert_eq!(found.subdivision(), subdivision, "round {round}: {text}");
            assert_eq!(found.to_string(), text, "round {round}");
            assert_eq!(
                LawRef::parse(&found.to_string()),
                Ok(found),
                "round {round}"
            );
        }
    }

    /// One character of a reference put in, taken out or changed.
    fn mutated(rng: &mut Lcg, text: &str) -> String {
        const CHARS: &[u8] = b"0123456789.abdorstuzA+ ";
        let mut chars: Vec<char> = text.chars().collect();
        let at = rng.below(chars.len() + 1);
        let new = char::from(CHARS[rng.below(CHARS.len())]);
        match rng.below(3) {
            0 => chars.insert(at, new),
            1 if at < chars.len() => {
                chars.remove(at);
            }
            _ if at < chars.len() => chars[at] = new,
            _ => chars.push(new),
        }
        chars.into_iter().collect()
    }

    #[test]
    fn property_a_reference_that_is_read_is_written_in_the_one_form() {
        let mut rng = Lcg(0x0001_e11a);
        let (mut read, mut refused) = (0, 0);
        for round in 0..ROUNDS {
            let (text, ..) = generated(&mut rng);
            let changed = mutated(&mut rng, &text);
            match LawRef::parse(&changed) {
                Ok(found) => {
                    assert_eq!(found.to_string(), changed, "round {round}: from {text}");
                    read += 1;
                }
                Err(e) => {
                    assert!(e.to_string().contains(&changed), "round {round}: {e}");
                    refused += 1;
                }
            }
        }
        assert!(read > 0 && refused > 0, "read {read}, refused {refused}");
    }
}
