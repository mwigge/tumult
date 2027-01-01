//! Route table: the single source of truth for authorization.

use tumult_auth::Role;

// ---------------------------------------------------------------------------
// Route table: (method, path template, minimum role). The single source of
// truth for authorization; `{...}` segments match exactly one path segment.
// Anything not listed fails closed at Admin.

pub const ROUTE_TABLE: &[(&str, &str, Role)] = &[
    // Reads: every GET is Viewer, except the user list (Admin).
    ("GET", "/api/overview", Role::Viewer),
    ("GET", "/api/timeseries", Role::Viewer),
    ("GET", "/api/experiments", Role::Viewer),
    ("GET", "/api/experiments/windows", Role::Viewer),
    ("GET", "/api/experiments/{id}", Role::Viewer),
    ("GET", "/api/dimensions", Role::Viewer),
    ("GET", "/api/metrics", Role::Viewer),
    ("GET", "/api/logs", Role::Viewer),
    ("GET", "/api/logs/volume", Role::Viewer),
    ("GET", "/api/entities", Role::Viewer),
    ("GET", "/api/entities/{key}/history", Role::Viewer),
    ("GET", "/api/traces", Role::Viewer),
    ("GET", "/api/traces/durations", Role::Viewer),
    ("GET", "/api/traces/{id}", Role::Viewer),
    ("GET", "/api/metrics/catalog", Role::Viewer),
    ("GET", "/api/metrics/query", Role::Viewer),
    ("GET", "/api/metrics/services", Role::Viewer),
    ("GET", "/api/topology", Role::Viewer),
    // A proposal to import: for those who can change what is declared.
    ("GET", "/api/topology/suggest", Role::Operator),
    ("GET", "/api/topology/sources", Role::Viewer),
    // A read of the telemetry: it stores nothing and declares nothing.
    ("GET", "/api/slo/suggest", Role::Viewer),
    // The SLOs of the lake: a read and a check for all, a draft for those
    // who can change what is declared, and a decision for an approver,
    // since an active SLO counts for DORA.
    ("GET", "/api/slos", Role::Viewer),
    ("GET", "/api/slos/{id}", Role::Viewer),
    ("GET", "/api/slos/{id}/runs", Role::Viewer),
    ("POST", "/api/slo/check", Role::Viewer),
    ("POST", "/api/slos", Role::Operator),
    ("POST", "/api/slos/{id}/activate", Role::Approver),
    ("POST", "/api/slos/{id}/retire", Role::Approver),
    ("GET", "/api/starmap", Role::Viewer),
    ("GET", "/api/starmap/dependants", Role::Viewer),
    ("GET", "/api/scores", Role::Viewer),
    ("GET", "/api/scores/tree", Role::Viewer),
    ("GET", "/api/gate/{target}", Role::Viewer),
    ("GET", "/api/risks", Role::Viewer),
    ("POST", "/api/risks/{id}/suppress", Role::Operator),
    ("POST", "/api/risks/{id}/recommend", Role::Operator),
    ("GET", "/api/posture", Role::Viewer),
    ("GET", "/api/coverage/layers", Role::Viewer),
    ("GET", "/api/dr", Role::Viewer),
    // The recorded changes of services: a read for all, a record for
    // those who deploy.
    ("GET", "/api/changes", Role::Viewer),
    ("POST", "/api/changes", Role::Operator),
    // Only a token for alerts opens the receiver, whatever the role; see
    // `token_kinds_for`.
    ("GET", "/api/alerts", Role::Viewer),
    ("POST", "/api/alerts/alertmanager", Role::Viewer),
    ("GET", "/api/alerts/suggestions", Role::Viewer),
    ("GET", "/api/alerts/expected", Role::Viewer),
    (
        "POST",
        "/api/alerts/suggestions/{id}/put-away",
        Role::Operator,
    ),
    ("GET", "/api/connectors", Role::Viewer),
    ("GET", "/api/odd-behaviour", Role::Viewer),
    ("GET", "/api/otel/conformance", Role::Viewer),
    ("GET", "/api/perf", Role::Viewer),
    ("GET", "/api/dora", Role::Viewer),
    ("GET", "/api/dora/{article}", Role::Viewer),
    ("GET", "/api/maturity", Role::Viewer),
    ("GET", "/api/roi/b_06.01.csv", Role::Viewer),
    ("GET", "/api/roi/imports", Role::Viewer),
    ("GET", "/api/roi/reconciliation", Role::Viewer),
    ("GET", "/api/dora/export/catalog", Role::Viewer),
    ("GET", "/api/dora/export/oscal", Role::Viewer),
    ("GET", "/api/dora/export/results", Role::Viewer),
    ("GET", "/api/dora/export/roi", Role::Viewer),
    // The handler gives the text of an incident to Operator and up only.
    ("GET", "/api/incidents", Role::Viewer),
    ("GET", "/api/incidents/{lei}/{ref}", Role::Viewer),
    // A cause is a word of a table of Tumult, never text of the incident.
    ("GET", "/api/incidents/{lei}/{ref}/causes", Role::Viewer),
    ("GET", "/api/perf/{target}", Role::Viewer),
    ("GET", "/api/perf/{target}/version", Role::Viewer),
    ("POST", "/api/perf/{target}/verdicts", Role::Operator),
    ("GET", "/api/forecast", Role::Viewer),
    ("GET", "/api/forecast/runs", Role::Viewer),
    ("GET", "/api/runs/{id}/impact", Role::Viewer),
    ("GET", "/api/manual/experiments", Role::Viewer),
    ("GET", "/api/manual/experiments/{id}", Role::Viewer),
    ("GET", "/api/manual/plans", Role::Viewer),
    ("GET", "/api/manual/plans/{id}", Role::Viewer),
    (
        "GET",
        "/api/manual/experiments/{id}/audit/verify",
        Role::Viewer,
    ),
    ("GET", "/api/manual/plans/{id}/audit/verify", Role::Viewer),
    (
        "GET",
        "/api/manual/experiments/{id}/attachments/{attachment_id}/file",
        Role::Viewer,
    ),
    ("GET", "/api/authoring/catalog", Role::Viewer),
    // What the generator suggests, and the drafts made of it: a read for
    // all, a draft for those who may ask for its run.
    ("GET", "/api/backlog", Role::Viewer),
    ("GET", "/api/candidates", Role::Viewer),
    ("GET", "/api/candidates/{id}", Role::Viewer),
    ("GET", "/api/drafts/{id}", Role::Viewer),
    ("POST", "/api/drafts", Role::Operator),
    ("GET", "/api/registry", Role::Viewer),
    ("GET", "/api/registry/{id}", Role::Viewer),
    ("GET", "/api/runs", Role::Viewer),
    ("GET", "/api/runs/{id}", Role::Viewer),
    ("GET", "/api/runs/{id}/audit/verify", Role::Viewer),
    ("GET", "/api/schedules", Role::Viewer),
    ("GET", "/api/events", Role::Viewer),
    ("GET", "/api/gamedays", Role::Viewer),
    ("GET", "/api/gamedays/board", Role::Viewer),
    ("GET", "/api/gamedays/{id}", Role::Viewer),
    ("GET", "/api/gamedays/{id}/scoreboard", Role::Viewer),
    ("GET", "/api/lake/status", Role::Viewer),
    ("GET", "/api/reports", Role::Viewer),
    ("GET", "/api/reports/v2", Role::Viewer),
    ("GET", "/api/reports/v2/{id}/pdf", Role::Viewer),
    ("GET", "/api/reports/v2/{id}/html", Role::Viewer),
    ("GET", "/api/reports/{name}", Role::Viewer),
    ("GET", "/api/me", Role::Viewer),
    ("GET", "/api/mcp/principal", Role::Viewer),
    ("GET", "/api/users", Role::Admin),
    // The daemon's live metric report is served outside `/api` but rides the
    // same auth middleware — as do the ops endpoints (deep health, readiness,
    // Prometheus metrics).
    ("GET", "/report", Role::Viewer),
    ("GET", "/healthz", Role::Viewer),
    ("GET", "/readyz", Role::Viewer),
    ("GET", "/metrics", Role::Viewer),
    // Viewer-level writes (no fault injection, no state change, no resolved
    // plan output — dry-run is Operator: the resolved plan carries
    // substituted secrets).
    ("POST", "/api/ask", Role::Viewer),
    ("POST", "/api/authoring/scaffold", Role::Viewer),
    ("POST", "/api/auth/login", Role::Viewer),
    ("POST", "/api/auth/logout", Role::Viewer),
    ("POST", "/api/auth/change-password", Role::Viewer),
    // Operator: run execution, imports, manual-evidence entry, reports.
    ("POST", "/api/runs", Role::Operator),
    ("POST", "/api/runs/dry-run", Role::Operator),
    ("POST", "/api/runs/stop-all", Role::Operator),
    ("POST", "/api/runs/{id}/stop", Role::Operator),
    ("POST", "/api/runs/validate", Role::Operator),
    ("POST", "/api/import/journal", Role::Operator),
    ("POST", "/api/import/gameday", Role::Operator),
    ("POST", "/api/incidents/import", Role::Operator),
    ("POST", "/api/incidents/{lei}/{ref}/links", Role::Operator),
    ("DELETE", "/api/incidents/{lei}/{ref}/links", Role::Operator),
    (
        "POST",
        "/api/incidents/{lei}/{ref}/causes/read",
        Role::Operator,
    ),
    ("POST", "/api/incidents/{lei}/{ref}/causes", Role::Operator),
    (
        "DELETE",
        "/api/incidents/{lei}/{ref}/causes",
        Role::Operator,
    ),
    ("POST", "/api/roi/imports", Role::Operator),
    ("DELETE", "/api/roi/imports/{id}", Role::Operator),
    ("POST", "/api/manual/experiments", Role::Operator),
    ("PUT", "/api/manual/experiments/{id}", Role::Operator),
    (
        "POST",
        "/api/manual/experiments/{id}/submit",
        Role::Operator,
    ),
    (
        "POST",
        "/api/manual/experiments/{id}/attachments",
        Role::Operator,
    ),
    ("POST", "/api/manual/import", Role::Operator),
    ("POST", "/api/manual/plans", Role::Operator),
    ("PATCH", "/api/manual/plans/{id}", Role::Operator),
    ("POST", "/api/manual/plans/{id}/cancel", Role::Operator),
    ("POST", "/api/reports/generate", Role::Operator),
    ("POST", "/api/reports/v2/generate", Role::Operator),
    ("POST", "/api/lake/export", Role::Operator),
    ("POST", "/api/schedules", Role::Operator),
    ("POST", "/api/schedules/{id}/enable", Role::Operator),
    ("POST", "/api/schedules/{id}/delete", Role::Operator),
    ("POST", "/api/gamedays/validate", Role::Operator),
    ("POST", "/api/gamedays/{id}/runs", Role::Operator),
    // Approver: manual-evidence review.
    (
        "POST",
        "/api/manual/experiments/{id}/verify",
        Role::Approver,
    ),
    (
        "POST",
        "/api/manual/experiments/{id}/reject",
        Role::Approver,
    ),
    // Approvals: the queue is a read; decisions need the Approver role;
    // break-glass is Admin-only (ADR-013).
    ("GET", "/api/approvals", Role::Viewer),
    // The handler also refuses an agent and an admin with environment scopes.
    ("GET", "/api/bindings", Role::Viewer),
    ("POST", "/api/bindings", Role::Admin),
    ("POST", "/api/bindings/{id}/delete", Role::Admin),
    ("POST", "/api/runs/{id}/approve", Role::Approver),
    ("POST", "/api/runs/{id}/reject", Role::Approver),
    ("POST", "/api/runs/{id}/break-glass", Role::Admin),
    // A pending rollback runs again at the request of an admin only.
    ("POST", "/api/runs/{id}/retry-rollback", Role::Admin),
    // Admin: removing stored entities with their history.
    ("DELETE", "/api/entities", Role::Admin),
    // Admin: replacing the org file.
    ("POST", "/api/org", Role::Admin),
    // Admin: replacing what a source of the topology declared.
    ("POST", "/api/topology", Role::Admin),
    ("DELETE", "/api/topology/sources/{source}", Role::Admin),
    // Admin: user and token management.
    ("POST", "/api/users", Role::Admin),
    ("POST", "/api/users/{id}/role", Role::Admin),
    ("POST", "/api/users/{id}/password", Role::Admin),
    ("POST", "/api/users/{id}/disable", Role::Admin),
    ("POST", "/api/users/{id}/scopes", Role::Admin),
    ("GET", "/api/tokens", Role::Admin),
    // Any signed-in user makes a token for MCP of their own; the handler
    // keeps every other token to an admin.
    ("POST", "/api/tokens", Role::Viewer),
    // Any signed-in user lists their own tokens, and revokes their own
    // tokens for MCP; the handler keeps every other token to an admin.
    ("GET", "/api/tokens/mine", Role::Viewer),
    ("POST", "/api/tokens/{id}/revoke", Role::Viewer),
    ("GET", "/api/webhooks", Role::Admin),
    ("POST", "/api/webhooks", Role::Admin),
    ("POST", "/api/webhooks/{id}/enable", Role::Admin),
    ("POST", "/api/webhooks/{id}/delete", Role::Admin),
];

/// Whether one path template matches a concrete path: a `{...}` segment
/// matches exactly one (non-empty) segment, literals match verbatim.
fn template_matches(template: &str, path: &str) -> bool {
    let t: Vec<&str> = template.split('/').collect();
    let p: Vec<&str> = path.split('/').collect();
    t.len() == p.len()
        && t.iter().zip(&p).all(|(t, p)| {
            if t.starts_with('{') && t.ends_with('}') {
                !p.is_empty()
            } else {
                t == p
            }
        })
}

/// Number of literal (non-`{...}`) segments — the specificity rank.
fn literal_segments(template: &str) -> usize {
    template
        .split('/')
        .filter(|s| !(s.starts_with('{') && s.ends_with('}')))
        .count()
}

/// The table entry that takes `(method, path)`: the most specific match
/// (most literal segments, so `/api/runs/dry-run` beats `/api/runs/{id}`).
fn entry_of(method: &str, path: &str) -> Option<&'static (&'static str, &'static str, Role)> {
    ROUTE_TABLE
        .iter()
        .filter(|(m, t, _)| *m == method && template_matches(t, path))
        .max_by_key(|(_, t, _)| literal_segments(t))
}

/// The path template of the route that takes `(method, path)`.
pub(crate) fn template_of(method: &str, path: &str) -> Option<&'static str> {
    entry_of(method, path).map(|(_, template, _)| *template)
}

/// The minimum role for `(method, path)`: the one of its table entry, or
/// [`Role::Admin`] when nothing matches: fail closed.
pub(crate) fn required_role(method: &str, path: &str) -> Role {
    entry_of(method, path).map_or(Role::Admin, |(_, _, role)| *role)
}
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_run_and_validate_beat_the_runs_id_template() {
        // Literal-heavy templates win over `/api/runs/{id}`.
        assert_eq!(required_role("POST", "/api/runs/stop-all"), Role::Operator);
        assert_eq!(required_role("GET", "/api/schedules"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/events"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/webhooks"), Role::Admin);
        assert_eq!(
            required_role("POST", "/api/gamedays/validate"),
            Role::Operator
        );
        assert_eq!(required_role("GET", "/api/gamedays/x"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/gamedays/board"), Role::Viewer);
        assert_eq!(
            required_role("GET", "/api/gamedays/x/scoreboard"),
            Role::Viewer
        );
        assert_eq!(required_role("GET", "/api/risks"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/posture"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/otel/conformance"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/dora"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/dora/24"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/maturity"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/forecast"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/runs/x/impact"), Role::Viewer);
        assert_eq!(
            required_role("POST", "/api/risks/r_1/suppress"),
            Role::Operator
        );
        assert_eq!(
            required_role("POST", "/api/risks/r_1/recommend"),
            Role::Operator
        );
        assert_eq!(
            required_role("POST", "/api/gamedays/x/runs"),
            Role::Operator
        );
        assert_eq!(required_role("POST", "/api/webhooks/x/delete"), Role::Admin);
        assert_eq!(
            required_role("POST", "/api/schedules/x/enable"),
            Role::Operator
        );
        assert_eq!(required_role("POST", "/api/runs/dry-run"), Role::Operator);
        assert_eq!(required_role("GET", "/report"), Role::Viewer);
        assert_eq!(required_role("GET", "/healthz"), Role::Viewer);
        assert_eq!(required_role("GET", "/readyz"), Role::Viewer);
        assert_eq!(required_role("GET", "/metrics"), Role::Viewer);
        assert_eq!(required_role("POST", "/api/runs/validate"), Role::Operator);
        assert_eq!(required_role("GET", "/api/runs/some-id"), Role::Viewer);
        assert_eq!(
            required_role("POST", "/api/runs/some-id/stop"),
            Role::Operator
        );
    }

    #[test]
    fn authoring_routes_are_viewer_level() {
        // Catalog reads and scaffolding never mutate the store and return no
        // resolved plan: same level as `POST /api/ask` and the MCP authoring
        // tools (dry-run is Operator — the resolved plan carries secrets).
        assert_eq!(required_role("GET", "/api/authoring/catalog"), Role::Viewer);
        assert_eq!(
            required_role("POST", "/api/authoring/scaffold"),
            Role::Viewer
        );
    }

    #[test]
    fn table_roles_match_the_design() {
        assert_eq!(required_role("GET", "/api/experiments"), Role::Viewer);
        // The DR view is a read, as the risk view is.
        assert_eq!(required_role("GET", "/api/dr"), Role::Viewer);
        // A change of a service is recorded by those who deploy.
        assert_eq!(required_role("GET", "/api/changes"), Role::Viewer);
        assert_eq!(required_role("POST", "/api/changes"), Role::Operator);
        // The alerts of other tools are a read too.
        assert_eq!(required_role("GET", "/api/alerts"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/connectors"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/odd-behaviour"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/alerts/expected"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/gate/payments-api"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/perf"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/perf/payments-api"), Role::Viewer);
        assert_eq!(
            required_role("GET", "/api/perf/payments-api/version"),
            Role::Viewer
        );
        assert_eq!(
            required_role("POST", "/api/perf/payments-api/verdicts"),
            Role::Operator
        );
        assert_eq!(required_role("GET", "/api/users"), Role::Admin);
        assert_eq!(required_role("POST", "/api/runs"), Role::Operator);
        assert_eq!(
            required_role("POST", "/api/manual/experiments/x/verify"),
            Role::Approver
        );
        assert_eq!(
            required_role("POST", "/api/manual/experiments/x/reject"),
            Role::Approver
        );
        // The audit verify of a record or a plan is a read, as for a run.
        assert_eq!(
            required_role("GET", "/api/manual/experiments/x/audit/verify"),
            Role::Viewer
        );
        assert_eq!(
            required_role("GET", "/api/manual/plans/x/audit/verify"),
            Role::Viewer
        );
        // A file is sent as evidence is entered, and read as a record is.
        assert_eq!(
            required_role("POST", "/api/manual/experiments/x/attachments"),
            Role::Operator
        );
        assert_eq!(
            required_role("GET", "/api/manual/experiments/x/attachments/y/file"),
            Role::Viewer
        );
        // Plans are entered like records; reading them is a view.
        assert_eq!(required_role("GET", "/api/manual/plans"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/manual/plans/x"), Role::Viewer);
        assert_eq!(required_role("POST", "/api/manual/plans"), Role::Operator);
        assert_eq!(
            required_role("PATCH", "/api/manual/plans/x"),
            Role::Operator
        );
        assert_eq!(
            required_role("POST", "/api/manual/plans/x/cancel"),
            Role::Operator
        );
        assert_eq!(required_role("POST", "/api/users"), Role::Admin);
        assert_eq!(required_role("GET", "/api/tokens"), Role::Admin);
        assert_eq!(required_role("POST", "/api/tokens"), Role::Viewer);
        assert_eq!(required_role("POST", "/api/tokens/x/revoke"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/tokens/mine"), Role::Viewer);
        // Removing stored evidence is not an operator's to do.
        assert_eq!(required_role("DELETE", "/api/entities"), Role::Admin);
        // The register of information is read as the DORA score is.
        assert_eq!(required_role("GET", "/api/roi/b_06.01.csv"), Role::Viewer);
        // So are its imports; an operator imports one, as a journal.
        assert_eq!(required_role("GET", "/api/roi/imports"), Role::Viewer);
        assert_eq!(required_role("POST", "/api/roi/imports"), Role::Operator);
        // The one who imports removes a wrong import.
        assert_eq!(
            required_role("DELETE", "/api/roi/imports/x"),
            Role::Operator
        );
        // And its reconciliation with the peers seen.
        assert_eq!(
            required_role("GET", "/api/roi/reconciliation"),
            Role::Viewer
        );
        // So is every DORA export.
        for export in ["catalog", "oscal", "results", "roi"] {
            let path = format!("/api/dora/export/{export}");
            assert_eq!(required_role("GET", &path), Role::Viewer, "{path}");
        }
        // Proposed SLIs are a read of the telemetry; saving one is not.
        assert_eq!(required_role("GET", "/api/slo/suggest"), Role::Viewer);
    }

    #[test]
    fn slos_are_read_and_checked_by_a_viewer_saved_by_an_operator_and_decided_by_an_approver() {
        assert_eq!(required_role("GET", "/api/slos"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/slos/orders"), Role::Viewer);
        assert_eq!(required_role("GET", "/api/slos/orders/runs"), Role::Viewer);
        assert_eq!(required_role("POST", "/api/slo/check"), Role::Viewer);
        assert_eq!(required_role("POST", "/api/slos"), Role::Operator);
        assert_eq!(
            required_role("POST", "/api/slos/orders/activate"),
            Role::Approver
        );
        assert_eq!(
            required_role("POST", "/api/slos/orders/retire"),
            Role::Approver
        );
        assert_eq!(required_role("DELETE", "/api/slos/orders"), Role::Admin);
    }

    #[test]
    fn incidents_are_read_by_a_viewer_and_imported_and_linked_by_an_operator() {
        assert_eq!(required_role("GET", "/api/incidents"), Role::Viewer);
        assert_eq!(
            required_role("GET", "/api/incidents/529900T8BM49AURSDO55/INC-1"),
            Role::Viewer
        );
        assert_eq!(
            required_role("POST", "/api/incidents/import"),
            Role::Operator
        );
        assert_eq!(
            required_role("POST", "/api/incidents/x/INC-1/links"),
            Role::Operator
        );
        assert_eq!(
            required_role("DELETE", "/api/incidents/x/INC-1/links"),
            Role::Operator
        );
        let causes = "/api/incidents/x/INC-1/causes";
        assert_eq!(required_role("GET", causes), Role::Viewer);
        assert_eq!(required_role("POST", causes), Role::Operator);
        assert_eq!(required_role("DELETE", causes), Role::Operator);
        let read = "/api/incidents/x/INC-1/causes/read";
        assert_eq!(required_role("POST", read), Role::Operator);
        assert_eq!(
            required_role("DELETE", "/api/incidents/x/INC-1"),
            Role::Admin
        );
    }

    #[test]
    fn unmatched_routes_fail_closed_at_admin() {
        assert_eq!(required_role("DELETE", "/api/runs"), Role::Admin);
        assert_eq!(required_role("POST", "/api/runs/some-id"), Role::Admin);
        assert_eq!(required_role("GET", "/api/nope"), Role::Admin);
        assert_eq!(required_role("POST", "/api/nope/nope"), Role::Admin);
    }

    #[test]
    fn template_matcher_segment_semantics() {
        assert!(template_matches("/api/runs/{id}", "/api/runs/abc"));
        assert!(!template_matches("/api/runs/{id}", "/api/runs/abc/stop"));
        assert!(!template_matches("/api/runs/{id}", "/api/runs"));
        assert!(template_matches(
            "/api/manual/experiments/{id}/verify",
            "/api/manual/experiments/x/verify"
        ));
    }
}
