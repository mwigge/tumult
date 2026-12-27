//! Who declared what. Each source of the declared topology, a file or an
//! importer, says what it knows of a service in rows of its own, and an
//! import replaces the rows of its own source only. The readers get one
//! node for each service and one edge for each dependency.
//!
//! When two sources name another owner or tier for a service, both stay in
//! the rows. The graph takes the first one in a fixed order: the source
//! [`DEFAULT_SOURCE`], which a person imports by hand, then the others by
//! name. The time of an import never decides.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{TopologyDoc, TopologyService};

/// The source of an import that names none.
pub const DEFAULT_SOURCE: &str = "file";
/// The longest name of a source, in characters.
const MAX_SOURCE_CHARS: usize = 63;

/// The name of a source of the declared topology: 1 to 63 lower-case
/// letters, digits, `-`, `_` and `.`, with a letter or a digit first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologySource(String);

/// The text is no name of a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadSource;

impl std::fmt::Display for BadSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "this is no name of a source. Write 1 to {MAX_SOURCE_CHARS} lower-case letters, \
             digits, '-', '_' and '.', with a letter or a digit first, such as team-shop"
        )
    }
}

impl std::error::Error for BadSource {}

impl std::str::FromStr for TopologySource {
    type Err = BadSource;

    fn from_str(name: &str) -> Result<Self, BadSource> {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        let taken = name.starts_with(plain)
            && name.len() <= MAX_SOURCE_CHARS
            && name.chars().all(|c| plain(c) || "-_.".contains(c));
        if !taken {
            return Err(BadSource);
        }
        Ok(Self(name.to_string()))
    }
}

impl Default for TopologySource {
    fn default() -> Self {
        Self(DEFAULT_SOURCE.to_string())
    }
}

impl std::fmt::Display for TopologySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl TopologySource {
    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What one source says of one service.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServiceDeclaration {
    pub source: String,
    pub service: String,
    pub owner: Option<String>,
    pub tier: Option<String>,
    /// `None` for a declaration of a release before 3.1.3, which kept no
    /// time.
    pub imported_at_ns: Option<i64>,
}

/// One source says that `service` depends on `depends_on`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DependencyDeclaration {
    pub source: String,
    pub service: String,
    pub depends_on: String,
    pub imported_at_ns: Option<i64>,
}

/// A source with what it says of a service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeclaredBy {
    pub source: String,
    pub owner: Option<String>,
    pub tier: Option<String>,
    pub imported_at_ns: Option<i64>,
}

/// A source that declares a dependency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DependencyDeclaredBy {
    pub source: String,
    pub imported_at_ns: Option<i64>,
}

/// One source and how much it declares.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceSummary {
    pub source: String,
    pub services: usize,
    pub dependencies: usize,
    /// When the source was imported last.
    pub imported_at_ns: Option<i64>,
}

/// One declared service, with each source that declares it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeclaredService {
    pub service: String,
    /// The owner that counts: that of the first source that names one.
    pub owner: Option<String>,
    /// The tier that counts, by the same rule.
    pub tier: Option<String>,
    /// Two sources name another owner or another tier.
    pub sources_differ: bool,
    /// In the order in which they count.
    pub declared_by: Vec<DeclaredBy>,
}

/// One declared dependency, with each source that declares it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeclaredDependency {
    pub from: String,
    pub to: String,
    pub declared_by: Vec<DependencyDeclaredBy>,
}

/// Who declared what.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeclaredTopology {
    /// In the order in which they count.
    pub sources: Vec<SourceSummary>,
    /// By name.
    pub services: Vec<DeclaredService>,
    /// By the two names.
    pub dependencies: Vec<DeclaredDependency>,
}

/// Everything the sources declare. The rows of one source are in the order
/// it wrote them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declarations {
    pub services: Vec<ServiceDeclaration>,
    pub dependencies: Vec<DependencyDeclaration>,
}

/// Where a source stands in the order in which the sources count.
fn order(source: &str) -> (bool, &str) {
    (source != DEFAULT_SOURCE, source)
}

/// A text that says something.
fn said(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.trim().is_empty())
}

/// Whether two of `declared_by` name another owner or another tier. A
/// source that names none does not differ.
#[must_use]
pub fn sources_differ(declared_by: &[DeclaredBy]) -> bool {
    let differ = |texts: Vec<&String>| texts.windows(2).any(|pair| pair[0] != pair[1]);
    differ(owners(declared_by).collect()) || differ(tiers(declared_by).collect())
}

/// The owners the sources name, the one that counts first.
fn owners(declared_by: &[DeclaredBy]) -> impl Iterator<Item = &String> {
    declared_by.iter().filter_map(|by| said(by.owner.as_ref()))
}

/// The tiers the sources name, the one that counts first.
fn tiers(declared_by: &[DeclaredBy]) -> impl Iterator<Item = &String> {
    declared_by.iter().filter_map(|by| said(by.tier.as_ref()))
}

impl Declarations {
    /// What the import of `doc` as `source` declares. A dependency that the
    /// file names twice is declared once.
    #[must_use]
    pub fn of_doc(source: &TopologySource, doc: &TopologyDoc, imported_at_ns: i64) -> Self {
        let mut declared = Self::default();
        for service in &doc.services {
            declared.services.push(ServiceDeclaration {
                source: source.to_string(),
                service: service.name.clone(),
                owner: service.owner.clone(),
                tier: service.tier.clone(),
                imported_at_ns: Some(imported_at_ns),
            });
            let mut named = HashSet::new();
            for dependency in &service.depends_on {
                if !named.insert(dependency) {
                    continue;
                }
                declared.dependencies.push(DependencyDeclaration {
                    source: source.to_string(),
                    service: service.name.clone(),
                    depends_on: dependency.clone(),
                    imported_at_ns: Some(imported_at_ns),
                });
            }
        }
        declared
    }

    /// What `source` declares, as the file that would declare it.
    #[must_use]
    pub fn doc_of(&self, source: &TopologySource) -> TopologyDoc {
        let mut services: Vec<TopologyService> = Vec::new();
        let mut places: BTreeMap<&str, usize> = BTreeMap::new();
        for row in self.services.iter().filter(|r| r.source == source.as_str()) {
            places.insert(&row.service, services.len());
            services.push(TopologyService {
                name: row.service.clone(),
                depends_on: Vec::new(),
                owner: row.owner.clone(),
                tier: row.tier.clone(),
            });
        }
        for row in &self.dependencies {
            if row.source != source.as_str() {
                continue;
            }
            if let Some(at) = places.get(row.service.as_str()) {
                services[*at].depends_on.push(row.depends_on.clone());
            }
        }
        TopologyDoc { services }
    }

    /// The one topology that the readers get: each service once, with the
    /// owner and the tier that count, and each dependency once.
    #[must_use]
    pub fn merged(&self) -> TopologyDoc {
        let mut depends_on: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let dependencies = self.dependencies_by_source();
        for (from, to) in dependencies.keys() {
            depends_on.entry(from).or_default().push((*to).to_string());
        }
        let services = self
            .services_by_source()
            .into_iter()
            .map(|(name, declared_by)| TopologyService {
                name: name.to_string(),
                depends_on: depends_on.remove(name).unwrap_or_default(),
                owner: owners(&declared_by).next().cloned(),
                tier: tiers(&declared_by).next().cloned(),
            })
            .collect();
        TopologyDoc { services }
    }

    /// Each declared service, by name, with its sources in the order in
    /// which they count.
    #[must_use]
    pub fn services_by_source(&self) -> BTreeMap<&str, Vec<DeclaredBy>> {
        let mut found: BTreeMap<&str, Vec<DeclaredBy>> = BTreeMap::new();
        for row in &self.services {
            found.entry(&row.service).or_default().push(DeclaredBy {
                source: row.source.clone(),
                owner: row.owner.clone(),
                tier: row.tier.clone(),
                imported_at_ns: row.imported_at_ns,
            });
        }
        for declared_by in found.values_mut() {
            declared_by.sort_by(|a, b| order(&a.source).cmp(&order(&b.source)));
        }
        found
    }

    /// Each declared dependency, by its two names, with its sources in the
    /// order in which they count.
    #[must_use]
    pub fn dependencies_by_source(&self) -> BTreeMap<(&str, &str), Vec<DependencyDeclaredBy>> {
        let mut found: BTreeMap<(&str, &str), Vec<DependencyDeclaredBy>> = BTreeMap::new();
        for row in &self.dependencies {
            found
                .entry((&row.service, &row.depends_on))
                .or_default()
                .push(DependencyDeclaredBy {
                    source: row.source.clone(),
                    imported_at_ns: row.imported_at_ns,
                });
        }
        for declared_by in found.values_mut() {
            declared_by.sort_by(|a, b| order(&a.source).cmp(&order(&b.source)));
        }
        found
    }

    /// The sources and how much each declares, in the order in which they
    /// count.
    #[must_use]
    pub fn sources(&self) -> Vec<SourceSummary> {
        let mut found: BTreeMap<(bool, &str), SourceSummary> = BTreeMap::new();
        for row in &self.services {
            let summary = found
                .entry(order(&row.source))
                .or_insert_with(|| SourceSummary {
                    source: row.source.clone(),
                    services: 0,
                    dependencies: 0,
                    imported_at_ns: None,
                });
            summary.services += 1;
            summary.imported_at_ns = summary.imported_at_ns.max(row.imported_at_ns);
        }
        for row in &self.dependencies {
            if let Some(summary) = found.get_mut(&order(&row.source)) {
                summary.dependencies += 1;
            }
        }
        found.into_values().collect()
    }

    /// Who declared what, for a person or a program to read.
    #[must_use]
    pub fn report(&self) -> DeclaredTopology {
        let services = self
            .services_by_source()
            .into_iter()
            .map(|(service, declared_by)| {
                let owner = owners(&declared_by).next().cloned();
                let tier = tiers(&declared_by).next().cloned();
                DeclaredService {
                    service: service.to_string(),
                    owner,
                    tier,
                    sources_differ: sources_differ(&declared_by),
                    declared_by,
                }
            })
            .collect();
        let dependencies = self
            .dependencies_by_source()
            .into_iter()
            .map(|((from, to), declared_by)| DeclaredDependency {
                from: from.to_string(),
                to: to.to_string(),
                declared_by,
            })
            .collect();
        DeclaredTopology {
            sources: self.sources(),
            services,
            dependencies,
        }
    }
}

/// What is said of a source that declares nothing, with the `sources` there
/// are.
#[must_use]
pub fn no_such_source(source: &TopologySource, sources: &[SourceSummary]) -> String {
    let names: Vec<&str> = sources.iter().map(|s| s.source.as_str()).collect();
    if names.is_empty() {
        return format!("no source named {source} declares anything. No source does yet");
    }
    format!(
        "no source named {source} declares anything. The sources are: {}",
        names.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::super::parse_topology;
    use super::*;

    /// What `source` declares with `toml`, imported at `at_ns`.
    fn declared(source: &str, toml: &str, at_ns: i64) -> Declarations {
        Declarations::of_doc(
            &source.parse().unwrap(),
            &parse_topology(toml).unwrap(),
            at_ns,
        )
    }

    /// The declarations of each of `all`, in their order.
    fn together(all: Vec<Declarations>) -> Declarations {
        let mut both = Declarations::default();
        for one in all {
            both.services.extend(one.services);
            both.dependencies.extend(one.dependencies);
        }
        both
    }

    const SHOP: &str = "[[service]]\nname = \"shop\"\ndepends_on = [\"db\", \"db\"]\n\
         owner = \"team-shop\"\n[[service]]\nname = \"db\"\n";
    const CATALOG: &str = "[[service]]\nname = \"shop\"\ndepends_on = [\"mail\", \"db\"]\n\
         owner = \"team-web\"\ntier = \"edge\"\n\
         [[service]]\nname = \"mail\"\n[[service]]\nname = \"db\"\nowner = \" \"\n";

    #[test]
    fn a_source_has_a_short_plain_name() {
        let longest = "a".repeat(63);
        for name in ["file", "team-shop", "9.a_b-", longest.as_str()] {
            assert_eq!(name.parse::<TopologySource>().unwrap().as_str(), name);
        }
        let too_long = "a".repeat(64);
        for name in ["", "-a", ".a", "Team", "a b", "a/b", "é", too_long.as_str()] {
            assert_eq!(name.parse::<TopologySource>(), Err(BadSource), "{name}");
        }
        assert_eq!(TopologySource::default().to_string(), "file");
        assert_eq!(
            BadSource.to_string(),
            "this is no name of a source. Write 1 to 63 lower-case letters, digits, '-', '_' \
             and '.', with a letter or a digit first, such as team-shop"
        );
    }

    #[test]
    fn the_owner_that_counts_is_that_of_file_and_then_of_the_first_name() {
        let file = declared("file", SHOP, 1);
        let catalog = declared("catalog", CATALOG, 9);
        let zoo = declared(
            "zoo",
            "[[service]]\nname = \"shop\"\nowner = \"team-zoo\"\n",
            99,
        );

        // Whichever rows come first, and whichever import came last.
        for all in [
            together(vec![file.clone(), catalog.clone(), zoo.clone()]),
            together(vec![zoo.clone(), catalog.clone(), file]),
        ] {
            let shop = all.merged().services.remove(2);
            assert_eq!(shop.name, "shop");
            assert_eq!(shop.owner.as_deref(), Some("team-shop"));
            assert_eq!(
                shop.tier.as_deref(),
                Some("edge"),
                "file names no tier, so that of the catalog counts"
            );
            assert_eq!(shop.depends_on, ["db", "mail"]);
        }
        let without_file = together(vec![zoo, catalog]).merged();
        assert_eq!(without_file.services[2].owner.as_deref(), Some("team-web"));
    }

    #[test]
    fn sources_differ_only_when_two_of_them_name_another_owner_or_tier() {
        let by = |owner: Option<&str>, tier: Option<&str>| DeclaredBy {
            source: "x".into(),
            owner: owner.map(str::to_string),
            tier: tier.map(str::to_string),
            imported_at_ns: None,
        };
        let same = [
            by(Some("a"), None),
            by(None, Some("t")),
            by(Some("a"), Some("t")),
        ];
        assert!(!sources_differ(&same));
        assert!(!sources_differ(&[by(Some("a"), None), by(Some(" "), None)]));
        assert!(!sources_differ(&[]));
        assert!(sources_differ(&[
            by(Some("a"), None),
            by(None, None),
            by(Some("b"), None)
        ]));
        assert!(sources_differ(&[by(None, Some("t")), by(None, Some("u"))]));
    }

    #[test]
    fn a_source_gives_back_the_file_it_was_made_of() {
        let all = together(vec![
            declared("catalog", CATALOG, 9),
            declared("file", SHOP, 1),
        ]);

        let catalog = all.doc_of(&"catalog".parse().unwrap());
        assert_eq!(catalog, parse_topology(CATALOG).unwrap());
        let file = all.doc_of(&TopologySource::default());
        assert_eq!(
            file.services[0].depends_on,
            ["db"],
            "named twice, kept once"
        );
        assert!(all.doc_of(&"nobody".parse().unwrap()).services.is_empty());
    }

    #[test]
    fn the_report_counts_each_source_and_names_who_declares_what() {
        let mut all = together(vec![
            declared("catalog", CATALOG, 9),
            declared("file", SHOP, 1),
        ]);
        all.services[4].imported_at_ns = None;

        let report = all.report();

        let summary = |source: &str, services, dependencies, at| SourceSummary {
            source: source.into(),
            services,
            dependencies,
            imported_at_ns: Some(at),
        };
        assert_eq!(
            report.sources,
            [summary("file", 2, 1, 1), summary("catalog", 3, 2, 9)]
        );
        let names: Vec<&str> = report.services.iter().map(|s| s.service.as_str()).collect();
        assert_eq!(names, ["db", "mail", "shop"]);
        let shop = &report.services[2];
        assert!(shop.sources_differ);
        assert_eq!(shop.owner.as_deref(), Some("team-shop"));
        assert_eq!(shop.tier.as_deref(), Some("edge"));
        assert_eq!(shop.declared_by[1].owner.as_deref(), Some("team-web"));
        assert!(!report.services[0].sources_differ);
        let to_db = &report.dependencies[0];
        assert_eq!((to_db.from.as_str(), to_db.to.as_str()), ("shop", "db"));
        let sources: Vec<&str> = to_db
            .declared_by
            .iter()
            .map(|b| b.source.as_str())
            .collect();
        assert_eq!(sources, ["file", "catalog"]);
    }

    #[test]
    fn a_source_that_declares_nothing_is_answered_with_those_there_are() {
        let nobody = "nobody".parse().unwrap();
        let all = declared("file", SHOP, 1);

        assert_eq!(
            no_such_source(&nobody, &all.sources()),
            "no source named nobody declares anything. The sources are: file"
        );
        assert_eq!(
            no_such_source(&nobody, &[]),
            "no source named nobody declares anything. No source does yet"
        );
    }
}
