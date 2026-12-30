//! Stand-ins for two incident tools, `PagerDuty` and incident.io. The forms
//! of their answers are those of the public API documents, and every value is
//! our own. No running tool gave them, so a test against them proves what
//! Tumult does, and not what the tools do.

use super::StandIn;
use crate::http_stub::Reply;

impl StandIn {
    /// A stand-in for `PagerDuty` with one open incident, one that is over
    /// and a review of that one. It takes the key `key`.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn pagerduty(key: &str) -> Self {
        let tool = Self::signed_in_by("authorization", &format!("Token token={key}"));
        let missing = r#"{"error":{"message":"Not Found","code":2100}}"#;
        // The word that is taught first wins, so the list of everything is last.
        for (word, body) in [
            ("triggered", PAGERDUTY_OPEN),
            ("resolved", PAGERDUTY_OVER),
            ("", NO_INCIDENT),
        ] {
            tool.teach_for(word, "GET", PAGERDUTY_INCIDENTS, [Reply::json(200, body)]);
        }
        tool.teach(
            "GET",
            "/incidents/reviews",
            [Reply::json(200, r#"{"incident_reviews":[],"more":false}"#)],
        );
        tool.teach(
            "GET",
            "/incidents/PSTAND2/review",
            [Reply::json(200, PAGERDUTY_REVIEW)],
        );
        tool.teach(
            "GET",
            "/incidents/PSTAND1/review",
            [Reply::json(404, missing)],
        );
        tool
    }

    /// A stand-in for incident.io with one open incident, one that is over
    /// and its post-mortem. It takes the key `key`, which may only view.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn incident_io(key: &str) -> Self {
        let tool = Self::signed_in_by("authorization", &format!("Bearer {key}"));
        for (path, body) in INCIDENT_IO_ANSWERS {
            tool.teach("GET", path, [Reply::json(200, body)]);
        }
        tool
    }
}

const PAGERDUTY_INCIDENTS: &str = "/incidents";

const NO_INCIDENT: &str = r#"{"incidents":[],"limit":100,"offset":0,"total":null,"more":false}"#;

const PAGERDUTY_OPEN: &str = r#"{"incidents":[
    {"id":"PSTAND1","type":"incident","summary":"[#41] orders-db is down","incident_number":41,
     "title":"orders-db is down","created_at":"2026-12-28T05:00:00Z",
     "updated_at":"2026-12-28T05:10:00Z","status":"acknowledged","urgency":"high",
     "html_url":"https://elsewhere.example/incidents/PSTAND1",
     "service":{"id":"PSVC1","type":"service_reference","summary":"orders-db"},
     "assignments":[{"at":"2026-12-28T05:00:00Z",
       "assignee":{"id":"PUSER1","type":"user_reference","summary":"Ada Example"}}],
     "acknowledgements":[{"at":"2026-12-28T05:10:00Z",
       "acknowledger":{"id":"PUSER1","type":"user_reference","summary":"Ada Example"}}],
     "last_status_change_at":"2026-12-28T05:10:00Z",
     "last_status_change_by":{"id":"PUSER1","type":"user_reference","summary":"Ada Example"},
     "priority":{"id":"PPRIO1","type":"priority_reference","summary":"P1"},
     "resolved_at":null}],
    "limit":100,"offset":0,"total":null,"more":false}"#;

const PAGERDUTY_OVER: &str = r#"{"incidents":[
    {"id":"PSTAND2","type":"incident","summary":"[#40] Checkout is slow","incident_number":40,
     "title":"Checkout is slow, Ada Example looks at it","created_at":"2026-12-27T10:00:00Z",
     "updated_at":"2026-12-27T12:00:00Z","status":"resolved","urgency":"low",
     "html_url":"https://elsewhere.example/incidents/PSTAND2",
     "service":{"id":"PSVC2","type":"service_reference","summary":"checkout"},
     "assignments":[],"acknowledgements":[],
     "last_status_change_at":"2026-12-27T11:00:00Z",
     "last_status_change_by":{"id":"PUSER1","type":"user_reference","summary":"Ada Example"},
     "priority":null,"resolved_at":"2026-12-27T11:00:00Z"}],
    "limit":100,"offset":0,"total":null,"more":false}"#;

const PAGERDUTY_REVIEW: &str = r#"{"incident_review":{"id":"REVIEW1","incident_id":"PSTAND2",
    "title":"Checkout is slow","status":"completed","sections":[
     {"title":"Summary","content":"The checkout answered in **9 s**.","priority":0,
      "required":true,"completed_at":null},
     {"title":"What happened","content":null,"priority":1,"required":false,"completed_at":null},
     {"title":"Root causes","content":"Ada Example (ada@example.com) found a lock on orders.",
      "priority":2,"required":false,"completed_at":null}],
    "ai_generated":false,"created_by":"PUSER1","created_at":"2026-12-27T11:30:00Z",
    "updated_at":"2026-12-27T12:00:00Z","completed_at":"2026-12-27T12:00:00Z"}}"#;

/// The good answers of an incident.io: path and body.
const INCIDENT_IO_ANSWERS: [(&str, &str); 5] = [
    (
        "/v1/identity",
        r#"{"identity":{"name":"tumult-reader","roles":["viewer"],"team_roles":[],"teams":[],
            "dashboard_url":"https://elsewhere.example/our-team"}}"#,
    ),
    (
        "/v2/incidents",
        r#"{"incidents":[
            {"id":"01STANDIN1","reference":"INC-41","name":"orders-db is down",
             "permalink":"https://elsewhere.example/incidents/41","visibility":"public",
             "mode":"standard","created_at":"2026-12-28T05:00:00.250Z",
             "updated_at":"2026-12-28T05:10:00Z","last_activity_at":"2026-12-28T05:10:00Z",
             "creator":{"user":{"id":"U1","name":"Ada Example","email":"ada@example.com",
               "role":"unset"}},
             "incident_role_assignments":[{"role":{"id":"R1","name":"Incident Lead"},
               "assignee":{"id":"U2","name":"Bo Sample","role":"unset"}}],
             "incident_status":{"id":"S1","name":"Investigating","category":"live"},
             "severity":{"id":"V1","name":"Major","rank":2},
             "custom_field_entries":[
               {"custom_field":{"id":"F1","name":"Affected services","field_type":"multi_select",
                 "options":[]},
                "values":[{"value_catalog_entry":{"id":"C1","name":"orders-db","aliases":[]}},
                 {"value_option":{"id":"O1","value":"checkout"}}]},
               {"custom_field":{"id":"F2","name":"Affected Team","field_type":"single_select",
                 "options":[]},
                "values":[{"value_option":{"id":"O2","value":"Payments"}}]}],
             "incident_timestamp_values":[]},
            {"id":"01STANDIN2","reference":"INC-40","name":"Checkout is slow",
             "visibility":"public","mode":"standard","created_at":"2026-12-27T10:00:00Z",
             "updated_at":"2026-12-27T12:00:00Z","last_activity_at":"2026-12-27T12:00:00Z",
             "creator":{"api_key":{"id":"K1","name":"Alertmanager token"}},
             "incident_role_assignments":[{"role":{"id":"R1","name":"Incident Lead"}}],
             "incident_status":{"id":"S2","name":"Documenting","category":"learning"},
             "custom_field_entries":[],
             "incident_timestamp_values":[
               {"incident_timestamp":{"id":"T1","name":"Impact started at","rank":1},
                "value":{"value":"2026-12-27T09:50:00Z"}},
               {"incident_timestamp":{"id":"T2","name":"Resolved at","rank":2},
                "value":{"value":"2026-12-27T11:00:00Z"}},
               {"incident_timestamp":{"id":"T3","name":"Closed at","rank":3}}],
             "postmortem_document_ids":["01STANDINDOC"]}],
            "pagination_meta":{"page_size":100,"total_record_count":2}}"#,
    ),
    (
        "/v1/postmortem_documents",
        r#"{"postmortem_documents":[],"pagination_meta":{"page_size":1}}"#,
    ),
    (
        "/v1/postmortem_documents/01STANDINDOC",
        r#"{"postmortem_document":{"id":"01STANDINDOC","incident_id":"01STANDIN2",
            "title":"INC-40: Checkout is slow","type":"in_app","status":"completed",
            "document_url":"https://elsewhere.example/post-mortems/1","exported_urls":[],
            "editors":[{"id":"U1","name":"Ada Example","email":"ada@example.com","role":"unset"}],
            "created_at":"2026-12-27T11:30:00Z","updated_at":"2026-12-27T12:00:00Z"}}"#,
    ),
    (
        "/v1/postmortem_documents/01STANDINDOC/content",
        r##"{"markdown":"# Checkout is slow\n\n## Cause\n\nAda Example found a lock on orders."}"##,
    ),
];
