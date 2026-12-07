//! The testing year: one calendar year in UTC, and what the lake holds of
//! it for one critical or important function.
//!
//! DORA Art. 13(5) asks for a yearly report to the management body, and
//! RTS 2024/1774 Art. 25 asks that the results of the plan tests reach
//! it. `GET /api/dora?year=` and `GET /api/maturity?year=` score one
//! year, and the R6 report lists the year of one function. A year runs
//! from 1 January 00:00 to 31 December 24:00, UTC. Evidence outside it is
//! left out, and the year is scored as of its last nanosecond, or as of
//! now while it runs. Every other rule of the score is unchanged.

use std::collections::BTreeMap;
use std::fmt;

use tumult_core::compliance::Requirement;

use super::coverage::{CellState, Matrix};
use super::loader::Loaded;
use super::model::{
    day_of, days_from_civil, format_day, Evidence, Function, Outcome, Source, DAY_NS,
};

/// The first year that can be asked for: the lake keeps no earlier time.
pub const FIRST_YEAR: i32 = 1970;

/// Why a year cannot be scored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YearError {
    /// The text is no year of four digits.
    Malformed(String),
    /// The year is before [`FIRST_YEAR`].
    TooEarly(i32),
    /// The year has not started yet.
    Future(i32),
}

impl fmt::Display for YearError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(text) => {
                write!(
                    f,
                    "year {text:?} is not a year: write it with four digits, as 2026"
                )
            }
            Self::TooEarly(year) => write!(f, "year {year} is before {FIRST_YEAR}"),
            Self::Future(year) => write!(f, "year {year} has not started yet"),
        }
    }
}

impl std::error::Error for YearError {}

/// One calendar year in UTC that has started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Year(i32);

impl Year {
    /// The year `text` names, as of `now_ns`: four digits, not before
    /// [`FIRST_YEAR`] and not after the year of `now_ns`.
    ///
    /// # Errors
    /// [`YearError`] when the text is no such year.
    pub fn parse(text: &str, now_ns: i64) -> Result<Self, YearError> {
        let malformed = || YearError::Malformed(text.to_string());
        if text.len() != 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(malformed());
        }
        let number = text.parse().map_err(|_| malformed())?;
        Self::of(number, now_ns)
    }

    /// The year `number`, as of `now_ns`.
    ///
    /// # Errors
    /// [`YearError`] when the year is before [`FIRST_YEAR`] or after the
    /// year of `now_ns`.
    pub fn of(number: i32, now_ns: i64) -> Result<Self, YearError> {
        if number < FIRST_YEAR {
            return Err(YearError::TooEarly(number));
        }
        if number > Self::containing(now_ns).0 {
            return Err(YearError::Future(number));
        }
        Ok(Self(number))
    }

    /// The year `now_ns` falls in.
    #[must_use]
    pub fn containing(now_ns: i64) -> Self {
        let day = format_day(day_of(now_ns));
        Self(day[..day.len() - 6].parse().unwrap_or(FIRST_YEAR))
    }

    /// The year as a number, as 2026.
    #[must_use]
    pub fn number(self) -> i32 {
        self.0
    }

    /// The first nanosecond of the year: 1 January 00:00 UTC.
    #[must_use]
    pub fn from_ns(self) -> i64 {
        days_from_civil(i64::from(self.0), 1, 1) * DAY_NS
    }

    /// The last nanosecond of the year: 31 December 23:59:59.999999999
    /// UTC.
    #[must_use]
    pub fn to_ns(self) -> i64 {
        days_from_civil(i64::from(self.0) + 1, 1, 1) * DAY_NS - 1
    }

    /// Whether `ns` falls in the year.
    #[must_use]
    pub fn holds(self, ns: i64) -> bool {
        (self.from_ns()..=self.to_ns()).contains(&ns)
    }

    /// The time the year is scored as of: its last nanosecond, or
    /// `now_ns` while the year runs.
    #[must_use]
    pub fn as_of(self, now_ns: i64) -> i64 {
        self.to_ns().min(now_ns)
    }

    /// The first and the last day of the year, as `YYYY-MM-DD`.
    #[must_use]
    pub fn days(self) -> (String, String) {
        (
            format_day(day_of(self.from_ns())),
            format_day(day_of(self.to_ns())),
        )
    }
}

/// Leave out the evidence of `loaded` that falls outside `year`.
pub fn keep_year(loaded: &mut Loaded, year: Year) {
    loaded.inputs.evidence.retain(|e| year.holds(e.at_ns));
}

/// The tests of one kind in the year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindTests {
    /// The test discipline, as `dr` or `chaos`.
    pub kind: String,
    /// Automated runs.
    pub runs: usize,
    /// Verified manual records.
    pub records: usize,
}

/// A registry row that binds the function and holds no evidence of the
/// year.
#[derive(Debug, Clone, Copy)]
pub struct Gap {
    pub req: &'static Requirement,
    /// `Unknown` when the feed of the row is not connected.
    pub state: CellState,
}

/// A test of the year that failed, with the tests of the same experiment
/// after it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finding<'a> {
    pub evidence: &'a Evidence,
    /// Tests of the same experiment after this one.
    pub retests: usize,
    /// The first of those tests that passed.
    pub closed_at_ns: Option<i64>,
}

/// What the lake holds of one function in one testing year.
#[derive(Debug, Clone)]
pub struct FunctionYear<'a> {
    pub function: &'a Function,
    /// The tests, oldest first.
    pub tests: Vec<&'a Evidence>,
    /// The tests per kind, by kind.
    pub kinds: Vec<KindTests>,
    /// The rows without evidence, in registry order.
    pub gaps: Vec<Gap>,
    /// The failed tests, oldest first.
    pub findings: Vec<Finding<'a>>,
    /// Tests that ran after a failed test of the same experiment.
    pub retests: usize,
}

impl FunctionYear<'_> {
    /// All tests of the year.
    #[must_use]
    pub fn test_count(&self) -> usize {
        self.tests.len()
    }

    /// The findings a later test closed.
    #[must_use]
    pub fn closed(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.closed_at_ns.is_some())
            .count()
    }
}

/// The tests of a function: evidence of a test kind, oldest first.
fn tests_of<'a>(matrix: &Matrix<'a>, function: &str) -> Vec<&'a Evidence> {
    let as_of_ns = matrix.ctx.inputs.as_of_ns;
    let mut tests: Vec<&Evidence> = matrix
        .ctx
        .evidence_for(function, as_of_ns)
        .filter(|e| e.kind.is_some())
        .collect();
    tests.sort_by_key(|e| (e.at_ns, e.id.as_str()));
    tests
}

fn per_kind(tests: &[&Evidence]) -> Vec<KindTests> {
    let mut kinds: BTreeMap<&str, KindTests> = BTreeMap::new();
    for test in tests {
        let kind = test.kind.as_deref().unwrap_or_default();
        let entry = kinds.entry(kind).or_insert_with(|| KindTests {
            kind: kind.to_string(),
            runs: 0,
            records: 0,
        });
        match test.source {
            Source::Run => entry.runs += 1,
            Source::Manual => entry.records += 1,
        }
    }
    kinds.into_values().collect()
}

/// The tests of the same experiment after `test`.
fn later<'t, 'a>(
    tests: &'t [&'a Evidence],
    test: &'t Evidence,
) -> impl Iterator<Item = &'a Evidence> + 't {
    tests
        .iter()
        .copied()
        .filter(move |t| t.experiment == test.experiment && t.at_ns > test.at_ns)
}

fn findings<'a>(tests: &[&'a Evidence]) -> Vec<Finding<'a>> {
    tests
        .iter()
        .filter(|t| t.outcome == Outcome::Failed)
        .map(|failed| Finding {
            evidence: failed,
            retests: later(tests, failed).count(),
            closed_at_ns: later(tests, failed)
                .find(|t| t.outcome == Outcome::Passed)
                .map(|t| t.at_ns),
        })
        .collect()
}

fn retests(tests: &[&Evidence]) -> usize {
    tests
        .iter()
        .filter(|test| {
            tests.iter().any(|failed| {
                failed.outcome == Outcome::Failed
                    && failed.experiment == test.experiment
                    && failed.at_ns < test.at_ns
            })
        })
        .count()
}

fn gaps(matrix: &Matrix<'_>, index: usize) -> Vec<Gap> {
    matrix
        .rows
        .iter()
        .filter_map(|row| {
            let cell = row.cells.iter().find(|c| c.function == index)?;
            let empty = cell.cell.best.is_none() && cell.cell.v == 0.0;
            empty.then_some(Gap {
                req: row.req,
                state: cell.cell.state,
            })
        })
        .collect()
}

/// The year of the function at `index` of the inputs of `matrix`. The
/// inputs hold the evidence of one year only ([`keep_year`]).
#[must_use]
pub fn function_year<'a>(matrix: &Matrix<'a>, index: usize) -> FunctionYear<'a> {
    let function = &matrix.ctx.inputs.functions[index];
    let tests = tests_of(matrix, &function.id);
    FunctionYear {
        function,
        kinds: per_kind(&tests),
        gaps: gaps(matrix, index),
        findings: findings(&tests),
        retests: retests(&tests),
        tests,
    }
}

#[cfg(test)]
mod tests {
    use tumult_core::compliance::EntityProfile;

    use super::super::model::{Inputs, Service, Tier};
    use super::super::params::HouseParams;
    use super::*;

    /// 2026-12-06 12:00 UTC.
    const NOW: i64 = 1_796_558_400_000_000_000;

    #[test]
    fn a_year_runs_from_the_first_to_the_last_nanosecond_in_utc() {
        let year = Year::parse("2025", NOW).unwrap();
        assert_eq!(year.number(), 2025);
        // 2025-01-01T00:00:00Z and 2026-01-01T00:00:00Z.
        assert_eq!(year.from_ns(), 1_735_689_600_000_000_000);
        assert_eq!(year.to_ns(), 1_767_225_600_000_000_000 - 1);
        assert!(year.holds(year.from_ns()));
        assert!(year.holds(year.to_ns()));
        assert!(!year.holds(year.from_ns() - 1));
        assert!(!year.holds(year.to_ns() + 1));
        assert_eq!(year.days(), ("2025-01-01".into(), "2025-12-31".into()));
    }

    #[test]
    fn a_past_year_is_scored_at_its_end_and_the_running_year_now() {
        let past = Year::parse("2025", NOW).unwrap();
        assert_eq!(past.as_of(NOW), past.to_ns());
        let running = Year::parse("2026", NOW).unwrap();
        assert_eq!(running.as_of(NOW), NOW);
        assert_eq!(Year::containing(NOW), running);
    }

    #[test]
    fn a_leap_year_has_366_days() {
        let year = Year::of(2024, NOW).unwrap();
        assert_eq!(year.to_ns() + 1 - year.from_ns(), 366 * DAY_NS);
    }

    #[test]
    fn a_future_an_early_or_a_malformed_year_is_refused() {
        assert_eq!(Year::parse("2027", NOW), Err(YearError::Future(2027)));
        assert_eq!(Year::parse("1969", NOW), Err(YearError::TooEarly(1969)));
        assert_eq!(Year::parse("1970", NOW).map(Year::number), Ok(1970));
        for text in ["", "26", "20266", "+202", "2O26", " 2026", "2026-01"] {
            assert_eq!(
                Year::parse(text, NOW),
                Err(YearError::Malformed(text.into())),
                "{text:?}"
            );
        }
        let said = YearError::Future(2027).to_string();
        assert_eq!(said, "year 2027 has not started yet");
    }

    /// A run of `experiment` against `cif-0001` on day `day` of 2026.
    fn test(id: &str, experiment: &str, day: i64, outcome: Outcome) -> Evidence {
        let at_ns = Year::of(2026, NOW).unwrap().from_ns() + day * DAY_NS;
        Evidence {
            experiment: experiment.into(),
            outcome,
            ..Evidence::run(id, "cif-0001", "chaos", at_ns)
        }
    }

    /// The inputs of one critical function, `cif-0001`, as of [`NOW`].
    fn inputs(evidence: Vec<Evidence>, services: Vec<Service>) -> Inputs {
        let mut inputs = Inputs::empty(NOW, EntityProfile::full());
        inputs.functions = vec![Function::new("cif-0001", Tier::Critical)];
        inputs.evidence = evidence;
        inputs.services = services;
        inputs
    }

    #[test]
    fn a_re_test_is_a_later_test_of_the_experiment_that_failed() {
        let evidence = vec![
            test("a1", "zone loss", 10, Outcome::Failed),
            test("a2", "zone loss", 20, Outcome::Passed),
            test("a3", "zone loss", 30, Outcome::Passed),
            test("b1", "pod kill", 40, Outcome::Passed),
        ];
        let inputs = inputs(evidence, Vec::new());
        let params = HouseParams::default();
        let matrix = Matrix::build(&inputs, &params);

        let year = function_year(&matrix, 0);

        assert_eq!(year.retests, 2);
        assert_eq!(year.findings.len(), 1);
        assert_eq!(year.findings[0].retests, 2);
        assert_eq!(year.closed(), 1);
    }

    #[test]
    fn a_row_with_a_value_and_no_run_or_record_is_no_gap() {
        let service = Service::observed("ledger", 3, &["cif-0001"], NOW);
        let inputs = inputs(Vec::new(), vec![service]);
        let params = HouseParams::default();
        let matrix = Matrix::build(&inputs, &params);
        let monitored = matrix.row("dora.art9.1").unwrap().cells[0].cell.clone();
        assert!(
            monitored.best.is_none() && monitored.v > 0.0,
            "{monitored:?}"
        );

        let year = function_year(&matrix, 0);

        let gaps: Vec<&str> = year.gaps.iter().map(|g| g.req.id).collect();
        assert!(!gaps.contains(&"dora.art9.1"), "{gaps:?}");
        assert!(gaps.contains(&"dora.art13.5"), "{gaps:?}");
    }
}
