//! The fields of the incident template of ITS (EU) 2025/302, Annex I and
//! Annex II, by number. A field with a closed list takes the token
//! Finansinspektionen (Sweden) uses in its DORA schemas, version 2: the
//! English label of the ITS in lower snake case.

use FieldKind::{
    Amount, Choice, Choices, Count, Duration, Flag, Lei, NotStored, Percent, Text, Time,
};

/// What a field holds, and so how its value is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Free text: not empty, at most [`TEXT_MAX_CHARS`] characters.
    Text,
    /// A UTC time, `YYYY-MM-DDThh:mm:ssZ`.
    Time,
    /// A length of time, `DD:HH:MM`, with one to three digits of days.
    Duration,
    /// One value of the list.
    Choice(&'static [&'static str]),
    /// Values of the list, each at most once. The list may be empty.
    Choices(&'static [&'static str]),
    /// `true` or `false`.
    Flag,
    /// A whole number of 0 or more.
    Count,
    /// A number from 0 to 100.
    Percent,
    /// A number of 0 or more, in the reporting currency.
    Amount,
    /// A LEI with valid check digits.
    Lei,
    /// Personal data or security data that Tumult does not need. The
    /// parser drops it and never reads its value.
    NotStored,
}

/// One field of the template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    /// The number of the field in the ITS, such as `2.1` or `1.3a`.
    pub id: &'static str,
    /// The name of the field, short.
    pub name: &'static str,
    /// What the field holds.
    pub kind: FieldKind,
}

/// The most characters a text field holds, as in the schemas of the
/// authorities.
pub const TEXT_MAX_CHARS: usize = 32_767;

/// Field 1.1, type of submission. Each value is the stage of a report.
pub const SUBMISSION_TYPES: &[&str] = &[
    "initial_notification",
    "intermediate_report",
    "final_report",
    "major_incident_reclassified_as_non-major",
];

const ENTITY_TYPES: &[&str] = &[
    "credit_institution",
    "payment_institution",
    "exempted_payment_institution",
    "account_information_service_provider",
    "electronic_money_institution",
    "exempted_electronic_money_institution",
    "investment_firm",
    "crypto-asset_service_provider",
    "issuer_of_asset-referenced_tokens",
    "central_securities_depository",
    "central_counterparty",
    "trading_venue",
    "trade_repository",
    "manager_of_alternative_investment_fund",
    "management_company",
    "data_reporting_service_provider",
    "insurance_and_reinsurance_undertaking",
    "insurance_intermediary_reinsurance_intermediary_and_ancillary_insurance_intermediary",
    "institution_for_occupational_retirement_provision",
    "credit_rating_agency",
    "administrator_of_critical_benchmarks",
    "crowdfunding_service_provider",
    "securitisation_repository",
];

const CURRENCIES: &[&str] = &[
    "BGN", "CHF", "CZK", "DKK", "EUR", "HUF", "ISK", "NOK", "PLN", "RON", "SEK",
];

const CRITERIA: &[&str] = &[
    "clients_financial_counterparts_and_transactions_affected",
    "geographical_spread",
    "data_losses",
    "economic_impact",
    "reputational_impact",
    "duration_and_service_downtime",
    "critical_services_affected",
];

const COUNTRIES: &[&str] = &[
    "AT", "BE", "BG", "CY", "CZ", "DE", "DK", "EE", "ES", "FI", "FR", "GR", "HR", "HU", "IE", "IS",
    "IT", "LI", "LT", "LU", "LV", "MT", "NL", "NO", "PL", "PT", "RO", "SE", "SI", "SK",
];

const DISCOVERY: &[&str] = &[
    "it_security",
    "staff",
    "internal_audit",
    "external_audit",
    "clients",
    "financial_counterparts",
    "third-party_provider",
    "attacker",
    "monitoring_systems",
    "authority_agency_law_enforcement_body",
    "other",
];

const NUMBERS_ACTUAL_OR_ESTIMATE: &[&str] = &[
    "actual_figures_for_clients_affected",
    "actual_figures_for_financial_counterparts_affected",
    "actual_figures_for_transactions_affected",
    "estimates_for_clients_affected",
    "estimates_for_financial_counterparts_affected",
    "estimates_for_transactions_affected",
    "no_impact_on_clients",
    "no_impact_on_financial_counterparts",
    "no_impact_on_transactions",
];

const REPUTATIONAL_IMPACT: &[&str] = &[
    "the_major_ict-related_incident_has_been_reflected_in_the_media",
    "the_major_ict-related_incident_has_resulted_in_repetitive_complaints_from_different_clients_or_financial_counterparts_on_client-facing_services_or_critical_business_relationships",
    "the_financial_entity_will_not_be_able_to_or_is_likely_not_to_be_able_to_meet_regulatory_requirements_as_a_result_of_the_major_ict-related_incident",
    "the_financial_entity_will_or_is_likely_to_lose_clients_or_financial_counterparts_with_a_material_impact_on_its_business_as_a_result_of_the_major_ict-related_incident",
];

const DURATION_ACTUAL_OR_ESTIMATE: &[&str] = &[
    "actual_figures",
    "estimates",
    "actual_figures_and_estimates",
    "no_information_available",
];

const MEMBER_STATE_IMPACT: &[&str] = &[
    "clients",
    "financial_counterparts",
    "branch_of_the_financial_entity",
    "financial_entities_within_the_group_carrying_out_activities_in_the_respective_member_state",
    "financial_market_infrastructure",
    "third-party_providers_that_may_be_common_to_other_financial_entities",
];

const DATA_LOSSES: &[&str] = &[
    "availability",
    "authenticity",
    "integrity",
    "confidentiality",
];

const INCIDENT_TYPES: &[&str] = &[
    "cybersecurity-related",
    "process_failure",
    "system_failure",
    "external_event",
    "payment-related",
    "other",
];

const THREAT_TECHNIQUES: &[&str] = &[
    "social_engineering_including_phishing",
    "ddos",
    "identity_theft",
    "data_encryption_for_impact_including_ransomware",
    "resource_hijacking",
    "data_exfiltration_and_manipulation_including_identity_theft",
    "data_destruction",
    "defacement",
    "supply-chain_attack",
    "other",
];

const YES_NO_UNKNOWN: &[&str] = &["yes", "no", "information_not_available"];

const OTHER_AUTHORITIES: &[&str] = &[
    "police_law_enforcement",
    "csirt",
    "data_protection_authority",
    "national_cybersecurity_agency",
    "none",
    "other",
];

const ROOT_CAUSES_HIGH_LEVEL: &[&str] = &[
    "malicious_actions",
    "process_failure",
    "system_failure_malfunction",
    "human_error",
    "external_event",
];

const ROOT_CAUSES_DETAILED: &[&str] = &[
    "malicious_actions_deliberate_internal_actions",
    "malicious_actions_deliberate_physical_damage_manipulation_theft",
    "malicious_actions_fraudulent_actions",
    "process_failure_insufficient_monitoring_or_failure_of_monitoring_and_control",
    "process_failure_insufficient_unclear_roles_and_responsibilities",
    "process_failure_ICT_risk_management_process_failure",
    "process_failure_insufficient_or_failure_of_ict_operations_and_ict_security_operations",
    "process_failure_insufficient_or_failure_of_ict_project_management",
    "process_failure_inadequacy_of_internal_policies_procedures_and_documentation",
    "process_failure_inadequate_ict_systems_acquisition_development_and_maintenance",
    "process_failure_other",
    "system_failure_hardware_capacity_and_performance",
    "system_failure_hardware_maintenance",
    "system_failure_hardware_obsolescence_ageing",
    "system_failure_software_compatibility_configuration",
    "system_failure_software_performance",
    "system_failure_network_configuration",
    "system_failure_physical_damage",
    "system_failure_other",
    "human_error_omission",
    "human_error_mistake",
    "human_error_skills_knowledge",
    "human_error_inadequate_human_resources",
    "human_error_miscommunication",
    "human_error_other",
    "external_event_natural_disasters_force_majeure",
    "external_event_third-party_failures",
    "external_event_other",
];

const ROOT_CAUSES_ADDITIONAL: &[&str] = &[
    "monitoring_of_policy_adherence",
    "monitoring_of_third-party_service_providers",
    "monitoring_and_verification_of_remediation_of_vulnerabilities",
    "identity_and_access_management",
    "encryption_and_cryptography",
    "logging",
    "failure_in_specifying_accurate_risk_tolerance_levels",
    "insufficient_vulnerability_and_threat_assessments",
    "inadequate_risk_treatment_measures",
    "poor_management_of_residual_ict_risks",
    "vulnerability_and_patch_management",
    "change_management",
    "capacity_and_performance_management",
    "ict_asset_management_and_information_classification",
    "backup_and_restore",
    "error_handling",
    "inadequate_ict_systems_acquisition_development_and_maintenance",
    "insufficient_or_failure_of_software_testing",
];

const fn spec(id: &'static str, name: &'static str, kind: FieldKind) -> FieldSpec {
    FieldSpec { id, name, kind }
}

/// Field 1.1, the type of submission: the stage of a report.
pub(super) const SUBMISSION: &FieldSpec = &FIELDS[0];

/// Field 2.1, the reference the financial entity gave the incident.
pub(super) const REFERENCE: &FieldSpec = &FIELDS[16];

/// Every field of the template, in the order of the ITS.
pub const FIELDS: &[FieldSpec] = &[
    spec("1.1", "Type of submission", Choice(SUBMISSION_TYPES)),
    spec("1.2", "Name of the entity submitting the report", Text),
    spec("1.3a", "LEI of the entity submitting the report", Lei),
    spec("1.3b", "EU ID of the entity submitting the report", Text),
    spec(
        "1.4",
        "Type of the affected financial entity",
        Choices(ENTITY_TYPES),
    ),
    spec("1.5", "Name of the affected financial entity", Text),
    spec("1.6", "LEI of the affected financial entity", Lei),
    spec("1.7", "Name of the primary contact person", NotStored),
    spec("1.8", "Email of the primary contact person", NotStored),
    spec("1.9", "Telephone of the primary contact person", NotStored),
    spec("1.10", "Name of the second contact person", NotStored),
    spec("1.11", "Email of the second contact person", NotStored),
    spec("1.12", "Telephone of the second contact person", NotStored),
    spec("1.13", "Name of the ultimate parent undertaking", Text),
    spec("1.14", "LEI of the ultimate parent undertaking", Lei),
    spec("1.15", "Reporting currency", Choice(CURRENCIES)),
    spec(
        "2.1",
        "Incident reference code of the financial entity",
        Text,
    ),
    spec("2.2", "Date and time of detection", Time),
    spec("2.3", "Date and time of classification as major", Time),
    spec("2.4", "Description of the incident", Text),
    spec(
        "2.5",
        "Classification criteria that triggered the report",
        Choices(CRITERIA),
    ),
    spec(
        "2.6",
        "Member states of the geographical spread",
        Choices(COUNTRIES),
    ),
    spec("2.7", "Discovery of the incident", Choice(DISCOVERY)),
    spec(
        "2.8",
        "Origin at a third-party provider or another financial entity",
        Text,
    ),
    spec("2.9", "Business continuity plan activated", Flag),
    spec("2.10", "Other information", Text),
    spec(
        "3.1",
        "Incident reference code of the competent authority",
        Text,
    ),
    spec("3.2", "Date and time of occurrence", Time),
    spec("3.3", "Date and time services were recovered", Time),
    spec("3.4", "Number of clients affected", Count),
    spec("3.5", "Percentage of clients affected", Percent),
    spec("3.6", "Number of financial counterparts affected", Count),
    spec(
        "3.7",
        "Percentage of financial counterparts affected",
        Percent,
    ),
    spec(
        "3.8",
        "Impact on relevant clients or financial counterparts",
        Flag,
    ),
    spec("3.9", "Number of affected transactions", Count),
    spec("3.10", "Percentage of affected transactions", Percent),
    spec("3.11", "Value of affected transactions", Amount),
    spec(
        "3.12",
        "Whether the numbers are actual or estimates",
        Choices(NUMBERS_ACTUAL_OR_ESTIMATE),
    ),
    spec("3.13", "Reputational impact", Choices(REPUTATIONAL_IMPACT)),
    spec("3.14", "Context of the reputational impact", Text),
    spec("3.15", "Duration of the incident", Duration),
    spec("3.16", "Service downtime", Duration),
    spec(
        "3.17",
        "Whether duration and downtime are actual or estimates",
        Choice(DURATION_ACTUAL_OR_ESTIMATE),
    ),
    spec(
        "3.18",
        "Types of impact in the member states",
        Choices(MEMBER_STATE_IMPACT),
    ),
    spec("3.19", "Impact in other member states", Text),
    spec("3.20", "Data losses", Choices(DATA_LOSSES)),
    spec("3.21", "Description of the data losses", Text),
    spec("3.22", "Critical services affected", Text),
    spec("3.23", "Type of the incident", Choices(INCIDENT_TYPES)),
    spec("3.24", "Other types of incidents", Text),
    spec(
        "3.25",
        "Threats and techniques of the threat actor",
        Choices(THREAT_TECHNIQUES),
    ),
    spec("3.26", "Other types of techniques", Text),
    spec(
        "3.27",
        "Affected functional areas and business processes",
        Text,
    ),
    spec(
        "3.28",
        "Affected infrastructure components",
        Choice(YES_NO_UNKNOWN),
    ),
    spec(
        "3.29",
        "Information about the affected infrastructure components",
        Text,
    ),
    spec(
        "3.30",
        "Impact on the financial interest of clients",
        Choice(YES_NO_UNKNOWN),
    ),
    spec(
        "3.31",
        "Reporting to other authorities",
        Choices(OTHER_AUTHORITIES),
    ),
    spec("3.32", "The other authorities", Text),
    spec("3.33", "Temporary actions taken or planned", Flag),
    spec("3.34", "Description of the temporary actions", Text),
    spec("3.35", "Indicators of compromise", NotStored),
    spec(
        "4.1",
        "High-level classification of root causes",
        Choices(ROOT_CAUSES_HIGH_LEVEL),
    ),
    spec(
        "4.2",
        "Detailed classification of root causes",
        Choices(ROOT_CAUSES_DETAILED),
    ),
    spec(
        "4.3",
        "Additional classification of root causes",
        Choices(ROOT_CAUSES_ADDITIONAL),
    ),
    spec("4.4", "Other types of root causes", Text),
    spec("4.5", "Information about the root causes", Text),
    spec("4.6", "Incident resolution", Text),
    spec("4.7", "Date and time the root cause was addressed", Time),
    spec("4.8", "Date and time the incident was resolved", Time),
    spec("4.9", "Why the resolution date differs from the plan", Text),
    spec(
        "4.10",
        "Risk to critical functions for resolution purposes",
        Text,
    ),
    spec("4.11", "Information for resolution authorities", Text),
    spec("4.12", "Threshold of the economic impact", Text),
    spec("4.13", "Gross direct and indirect costs and losses", Amount),
    spec("4.14", "Financial recoveries", Amount),
    spec("4.15", "Recurring non-major incidents", Text),
    spec("4.16", "Date and time of the recurring incidents", Time),
];

/// The field numbered `id`, or `None` when the template has none.
#[must_use]
pub fn field(id: &str) -> Option<&'static FieldSpec> {
    FIELDS.iter().find(|spec| spec.id == id)
}
