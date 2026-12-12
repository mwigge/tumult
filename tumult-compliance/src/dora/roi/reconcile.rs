//! The reconciliation of the register of information (DORA Art. 28(3),
//! gap G9): the register an entity filed, set against what Tumult sees.
//!
//! Tumult sees external peers: the databases, brokers and vendor APIs that
//! the services of a function call, the ext nodes of the Star Map. The
//! register lists providers (`B_05.01`). An ext node is not a provider:
//! one provider can stand behind many peers, and a peer can be the
//! entity's own. So a person binds the two in the org file ([`Binding`]):
//!
//! ```yaml
//! providers:
//!   - code: 549300CLOUDPROVIDR38    # B_05.01 c0010 in the register
//!     peers: [card-gateway, "*.stripe.com"]
//! own_peers: [payments-db]          # peers that are the entity's own
//! ```
//!
//! A pattern names a peer as the Star Map does, with or without `ext:`. A
//! `*` matches any run of characters. Tumult never matches a peer to a
//! provider by a name or a domain alone.
//!
//! [`reconcile`] takes the register in force for one legal entity
//! ([`in_force`]) and each peer that an active function of the entity
//! reaches in at most four calls. It gives each peer its [`Cover`]:
//!
//! - `provider`: the binding names a provider for the peer, and `B_05.01`
//!   of the register lists that provider (its code in `c0010`).
//! - `own`: an own pattern matches the peer.
//! - `not_in_register`: nothing covers the peer. This is the finding
//!   `peer_not_in_register`. It names each provider the binding gives for
//!   the peer that the register does not list.
//!
//! A finding does not undo the reconciliation: the register was still
//! reconciled, and the finding shows as a risk.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use tumult_lake::{IctFunction, RoiProvider, StoredRoiImport};

use crate::dora::model::Tier;
use crate::org::glob_match;

/// The prefix of the id of an ext node on the Star Map. A pattern may
/// carry it.
pub const EXT_PREFIX: &str = "ext:";

/// One provider of the register and the peers of its services.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderPeers {
    /// The code of the provider: `B_05.01` column `c0010`, such as its LEI.
    pub code: String,
    /// The peers of the provider, as patterns.
    pub peers: Vec<String>,
}

/// How the register of information binds to the peers Tumult sees, as the
/// org file declares it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Binding {
    pub providers: Vec<ProviderPeers>,
    /// The peers that are the entity's own, not a provider's, as patterns.
    pub own_peers: Vec<String>,
}

/// The name of each peer to the ids of the functions that reach it.
pub type Reach = BTreeMap<String, BTreeSet<String>>;

/// A function that reaches a peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaching {
    pub id: String,
    pub tier: Tier,
}

/// How the register covers one peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cover {
    /// A provider of `B_05.01` that the binding names for the peer.
    Provider {
        code: String,
        /// Its legal name, when the register keeps one.
        name: Option<String>,
    },
    /// The binding lists the peer as the entity's own.
    Own,
    /// Nothing covers the peer. `bound_to` holds each provider code the
    /// binding names for the peer that `B_05.01` does not list.
    NotInRegister { bound_to: Vec<String> },
}

impl Cover {
    /// Stable lower-case name, as the API gives it.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Provider { .. } => "provider",
            Self::Own => "own",
            Self::NotInRegister { .. } => "not_in_register",
        }
    }
}

/// One peer that an active function of the legal entity reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerCover {
    /// The name of the peer.
    pub peer: String,
    /// The functions that reach it, by id.
    pub functions: Vec<Reaching>,
    pub cover: Cover,
}

impl PeerCover {
    /// Whether nothing covers the peer: the finding.
    #[must_use]
    pub fn is_finding(&self) -> bool {
        matches!(self.cover, Cover::NotInRegister { .. })
    }

    /// Whether a critical or important function reaches the peer.
    #[must_use]
    pub fn reached_by_critical_or_important(&self) -> bool {
        self.functions
            .iter()
            .any(|f| f.tier.is_critical_or_important())
    }
}

/// The register in force for one legal entity, set against the peers its
/// functions reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciliation {
    pub lei: String,
    /// The import of the register in force.
    pub import_id: String,
    /// The reference date the register names.
    pub ref_date: Option<NaiveDate>,
    /// When the register was last sent by the as-of time: Tumult
    /// reconciles it from then.
    pub imported_at_ns: i64,
    /// Each peer, by name.
    pub peers: Vec<PeerCover>,
}

impl Reconciliation {
    /// The peers that nothing covers.
    pub fn findings(&self) -> impl Iterator<Item = &PeerCover> {
        self.peers.iter().filter(|p| p.is_finding())
    }
}

/// Set the register `filed` (its import and the providers of its
/// `B_05.01`) against the peers in `reach`, for the active functions of
/// its legal entity in `functions`, as `binding` binds them. A peer that
/// only other functions reach is left out.
#[must_use]
pub fn reconcile(
    filed: &StoredRoiImport,
    providers: &[RoiProvider],
    functions: &[IctFunction],
    reach: &Reach,
    binding: &Binding,
) -> Reconciliation {
    let tiers: BTreeMap<&str, Tier> = functions
        .iter()
        .filter(|f| f.active && f.lei == filed.lei)
        .map(|f| (f.function_id.as_str(), Tier::parse(&f.tier)))
        .collect();
    let listed: BTreeMap<&str, Option<&str>> = providers
        .iter()
        .filter_map(|p| Some((p.code.as_deref()?, p.legal_name.as_deref())))
        .collect();
    let peers = reach
        .iter()
        .filter_map(|(peer, reached_by)| {
            let functions: Vec<Reaching> = reached_by
                .iter()
                .filter_map(|id| {
                    let tier = *tiers.get(id.as_str())?;
                    Some(Reaching {
                        id: id.clone(),
                        tier,
                    })
                })
                .collect();
            if functions.is_empty() {
                return None;
            }
            Some(PeerCover {
                peer: peer.clone(),
                functions,
                cover: cover(peer, binding, &listed),
            })
        })
        .collect();
    Reconciliation {
        lei: filed.lei.clone(),
        import_id: filed.import.import_id.clone(),
        ref_date: filed.ref_date,
        imported_at_ns: filed.import.imported_at_ns,
        peers,
    }
}

/// How the register covers `peer`: a provider the binding names for it
/// and `listed` holds comes first, then an own pattern.
fn cover(peer: &str, binding: &Binding, listed: &BTreeMap<&str, Option<&str>>) -> Cover {
    let bound: Vec<&str> = binding
        .providers
        .iter()
        .filter(|p| p.peers.iter().any(|pattern| names(pattern, peer)))
        .map(|p| p.code.as_str())
        .collect();
    if let Some((code, name)) = bound.iter().find_map(|code| listed.get_key_value(code)) {
        return Cover::Provider {
            code: (*code).to_owned(),
            name: name.map(str::to_owned),
        };
    }
    if binding.own_peers.iter().any(|pattern| names(pattern, peer)) {
        return Cover::Own;
    }
    Cover::NotInRegister {
        bound_to: bound.into_iter().map(str::to_owned).collect(),
    }
}

/// The register in force at `as_of_ns`, of the imports `imports` of one
/// legal entity, each time a file was sent: of those sent by then, the one
/// that holds `B_05.01`, then the one of the latest reference date, then
/// the one sent last. A table file has no reference date, so a package
/// with `B_05.01` stays in force over it. A file sent again counts from
/// the time it was sent again.
#[must_use]
pub fn in_force(imports: Vec<StoredRoiImport>, as_of_ns: i64) -> Option<StoredRoiImport> {
    imports
        .into_iter()
        .filter(|i| i.import.imported_at_ns <= as_of_ns)
        .max_by_key(|i| (i.counts.providers > 0, i.ref_date, i.import.imported_at_ns))
}

/// Whether the pattern `pattern` names the peer `peer`.
#[must_use]
pub fn names(pattern: &str, peer: &str) -> bool {
    glob_match(pattern.strip_prefix(EXT_PREFIX).unwrap_or(pattern), peer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_lake::{RoiCounts, RoiImport};

    const LEI: &str = "529900T8BM49AURSDO55";
    const OTHER_LEI: &str = "506700GE1G29325QX363";
    const CLOUD: &str = "549300CLOUDPROVIDR38";
    const GONE: &str = "549300GONEPROVIDER77";

    fn filed() -> StoredRoiImport {
        StoredRoiImport {
            import: RoiImport {
                import_id: "imp-1".into(),
                file_name: "package.zip".into(),
                file_sha256: "00".into(),
                imported_by: "olga".into(),
                imported_at_ns: 1_000,
            },
            lei: LEI.into(),
            scope: Some("IND".into()),
            ref_date: NaiveDate::from_ymd_opt(2026, 12, 31),
            module: Some("dora/4.0".into()),
            counts: RoiCounts::default(),
            warnings: Vec::new(),
        }
    }

    fn provider(code: &str, name: Option<&str>) -> RoiProvider {
        RoiProvider {
            line: 2,
            code: Some(code.into()),
            code_type: Some("eba_qCO:qx2000".into()),
            other_code: None,
            other_code_type: None,
            legal_name: name.map(str::to_owned),
            latin_name: None,
            person_type: Some("eba_CT:x212".into()),
            hq_country: Some("eba_GA:DE".into()),
            parent_code: None,
            parent_code_type: None,
            redacted: false,
        }
    }

    fn function(id: &str, tier: &str, lei: &str) -> IctFunction {
        IctFunction {
            function_id: id.into(),
            lei: lei.into(),
            tier: tier.into(),
            active: true,
            ..IctFunction::default()
        }
    }

    /// Checkout (critical) and Reports (other) of `LEI`.
    fn functions() -> Vec<IctFunction> {
        vec![
            function("cif-0001", "critical", LEI),
            function("cif-0002", "other", LEI),
        ]
    }

    fn reach(rows: &[(&str, &[&str])]) -> Reach {
        rows.iter()
            .map(|(peer, by)| {
                let by = by.iter().map(|id| (*id).to_string()).collect();
                ((*peer).to_string(), by)
            })
            .collect()
    }

    fn bound(code: &str, peers: &[&str]) -> ProviderPeers {
        ProviderPeers {
            code: code.into(),
            peers: peers.iter().map(|p| (*p).to_string()).collect(),
        }
    }

    fn covers(result: &Reconciliation) -> Vec<(&str, &Cover)> {
        result
            .peers
            .iter()
            .map(|p| (p.peer.as_str(), &p.cover))
            .collect()
    }

    #[test]
    fn a_peer_bound_to_a_provider_the_register_lists_is_covered_by_that_provider() {
        let binding = Binding {
            providers: vec![bound(CLOUD, &["card-gateway"])],
            own_peers: Vec::new(),
        };

        let result = reconcile(
            &filed(),
            &[provider(CLOUD, Some("Cloud Provider GmbH"))],
            &functions(),
            &reach(&[("card-gateway", &["cif-0001"])]),
            &binding,
        );

        assert_eq!(
            covers(&result),
            [(
                "card-gateway",
                &Cover::Provider {
                    code: CLOUD.into(),
                    name: Some("Cloud Provider GmbH".into()),
                }
            )]
        );
        assert_eq!(result.findings().count(), 0);
        assert_eq!(result.lei, LEI);
        assert_eq!(result.import_id, "imp-1");
        assert_eq!(result.ref_date, NaiveDate::from_ymd_opt(2026, 12, 31));
        assert_eq!(result.imported_at_ns, 1_000);
    }

    #[test]
    fn a_peer_nothing_covers_is_not_in_the_register() {
        let result = reconcile(
            &filed(),
            &[provider(CLOUD, None)],
            &functions(),
            &reach(&[("payments-db", &["cif-0001", "cif-0002"])]),
            &Binding::default(),
        );

        let peer = &result.peers[0];
        assert_eq!(peer.peer, "payments-db");
        assert_eq!(peer.cover, Cover::NotInRegister { bound_to: vec![] });
        assert!(peer.is_finding());
        assert_eq!(
            peer.functions,
            [
                Reaching {
                    id: "cif-0001".into(),
                    tier: Tier::Critical
                },
                Reaching {
                    id: "cif-0002".into(),
                    tier: Tier::Other
                },
            ]
        );
        assert!(peer.reached_by_critical_or_important());
        assert_eq!(result.findings().count(), 1);
    }

    /// The binding is a person's word. The register must list the provider
    /// too, or the peer is not in it.
    #[test]
    fn a_peer_bound_to_a_provider_the_register_does_not_list_is_not_in_the_register() {
        let binding = Binding {
            providers: vec![bound(GONE, &["card-gateway"])],
            own_peers: Vec::new(),
        };

        let result = reconcile(
            &filed(),
            &[provider(CLOUD, None)],
            &functions(),
            &reach(&[("card-gateway", &["cif-0002"])]),
            &binding,
        );

        assert_eq!(
            covers(&result),
            [(
                "card-gateway",
                &Cover::NotInRegister {
                    bound_to: vec![GONE.into()]
                }
            )]
        );
        assert!(!result.peers[0].reached_by_critical_or_important());
    }

    #[test]
    fn an_own_peer_is_covered_and_a_listed_provider_comes_first() {
        let binding = Binding {
            providers: vec![
                bound(GONE, &["ledger-db"]),
                bound(CLOUD, &["*.cloud.example"]),
            ],
            own_peers: vec!["ext:ledger-*".into(), "api.cloud.example".into()],
        };

        let result = reconcile(
            &filed(),
            &[provider(CLOUD, None)],
            &functions(),
            &reach(&[
                ("api.cloud.example", &["cif-0001"]),
                ("ledger-db", &["cif-0001"]),
            ]),
            &binding,
        );

        assert_eq!(
            covers(&result),
            [
                (
                    "api.cloud.example",
                    &Cover::Provider {
                        code: CLOUD.into(),
                        name: None
                    }
                ),
                ("ledger-db", &Cover::Own),
            ]
        );
        assert_eq!(result.findings().count(), 0);
    }

    /// A retired function and a function of another legal entity are not
    /// in this register, so a peer only they reach is left out.
    #[test]
    fn only_the_active_functions_of_the_legal_entity_count() {
        let mut retired = function("cif-0003", "critical", LEI);
        retired.active = false;
        let mut rows = functions();
        rows.extend([retired, function("cif-0009", "critical", OTHER_LEI)]);

        let result = reconcile(
            &filed(),
            &[],
            &rows,
            &reach(&[
                ("old-db", &["cif-0003"]),
                ("their-db", &["cif-0009"]),
                ("shared-db", &["cif-0002", "cif-0003", "cif-0009"]),
            ]),
            &Binding::default(),
        );

        assert_eq!(result.peers.len(), 1, "{result:?}");
        assert_eq!(result.peers[0].peer, "shared-db");
        assert_eq!(
            result.peers[0].functions,
            [Reaching {
                id: "cif-0002".into(),
                tier: Tier::Other
            }]
        );
    }

    /// The import `id` as it was sent at `at`: of the reference date
    /// `ref_date`, with `providers` rows of `B_05.01`.
    fn sent(id: &str, at: i64, ref_date: Option<&str>, providers: u64) -> StoredRoiImport {
        let mut import = filed();
        import.import.import_id = id.into();
        import.import.imported_at_ns = at;
        import.ref_date = ref_date.map(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap());
        import.counts.providers = providers;
        import
    }

    fn id(found: Option<StoredRoiImport>) -> Option<String> {
        found.map(|i| i.import.import_id)
    }

    /// A table file of B_06.01 alone lists no provider. It does not take
    /// the place of the package the entity filed.
    #[test]
    fn an_import_with_b_05_01_stays_in_force_over_a_later_one_without_it() {
        let package_then_table = vec![
            sent("package", 10, Some("2026-12-31"), 2),
            sent("table", 20, None, 0),
        ];
        let providers_then_bare = vec![
            sent("providers", 10, None, 1),
            sent("bare", 20, Some("2026-12-31"), 0),
        ];

        assert_eq!(id(in_force(package_then_table, 30)), Some("package".into()));
        assert_eq!(
            id(in_force(providers_then_bare, 30)),
            Some("providers".into())
        );
    }

    #[test]
    fn the_register_of_the_latest_reference_date_is_in_force_whenever_it_was_sent() {
        let imports = vec![
            sent("2026", 10, Some("2026-12-31"), 2),
            sent("2025", 20, Some("2025-12-31"), 2),
            sent("table", 30, None, 2),
        ];

        assert_eq!(id(in_force(imports, 40)), Some("2026".into()));
    }

    /// A register sent again counts from the time it was sent again, so it
    /// is in force again over another of the same reference date.
    #[test]
    fn a_register_sent_again_is_in_force_again() {
        let imports = || {
            vec![
                sent("first", 10, Some("2026-12-31"), 2),
                sent("fixed", 20, Some("2026-12-31"), 2),
                sent("first", 30, Some("2026-12-31"), 2),
            ]
        };

        assert_eq!(id(in_force(imports(), 25)), Some("fixed".into()));
        let again = in_force(imports(), 40).unwrap();
        assert_eq!(again.import.import_id, "first");
        assert_eq!(again.import.imported_at_ns, 30);
    }

    #[test]
    fn of_imports_alike_the_newest_made_by_then_is_in_force() {
        let imports = || vec![sent("old", 10, None, 0), sent("new", 20, None, 0)];

        assert_eq!(id(in_force(imports(), 25)), Some("new".into()));
        assert_eq!(id(in_force(imports(), 20)), Some("new".into()));
        assert_eq!(id(in_force(imports(), 15)), Some("old".into()));
        assert_eq!(id(in_force(imports(), 9)), None);
        assert_eq!(id(in_force(Vec::new(), 30)), None);
    }

    #[test]
    fn a_pattern_names_a_peer_with_or_without_the_prefix_of_its_node() {
        assert!(names("card-gateway", "card-gateway"));
        assert!(names("ext:card-gateway", "card-gateway"));
        assert!(names("*.stripe.com", "api.stripe.com"));
        assert!(!names("card-gateway", "ext:card-gateway"));
        assert!(!names("*.stripe.com", "stripe.com"));
        assert_eq!(Cover::Own.as_str(), "own");
        assert_eq!(
            Cover::Provider {
                code: CLOUD.into(),
                name: None
            }
            .as_str(),
            "provider"
        );
        assert_eq!(
            Cover::NotInRegister { bound_to: vec![] }.as_str(),
            "not_in_register"
        );
    }
}
