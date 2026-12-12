//! The value tables of the CSSF: each token of a closed list of the DICTIR
//! schema v1.0.0, with the token of the template (the FI token, the English
//! label of ITS 2025/302 in lower snake case).
//!
//! The CSSF writes its tokens in upper case and shortens some, so each
//! list has a table, not a change of case. The tables follow the order of
//! the CSSF schema. Two lists differ in what they hold:
//!
//! - Field 1.4: the CSSF list has no insurance undertakings and no
//!   insurance intermediaries, and calls the credit rating agency
//!   `CREDIT_RATING_AGENCY_RE`.
//! - Field 2.6: the CSSF lists 212 countries. The template takes the 30
//!   states of the EEA, so any other country refuses the file.

use super::ValueTable;

const fn table(field: &'static str, values: &'static [(&'static str, &'static str)]) -> ValueTable {
    ValueTable { field, values }
}

/// Field 1.4, type of the affected financial entity: `financialEntityType`.
pub(super) const ENTITY_TYPES: ValueTable = table(
    "1.4",
    &[
        ("CREDIT_INSTITUTION", "credit_institution"),
        ("PAYMENT_INSTITUTION", "payment_institution"),
        (
            "EXEMPTED_PAYMENT_INSTITUTION",
            "exempted_payment_institution",
        ),
        (
            "ACCOUNT_INFORMATION_SERVICE_PROVIDER",
            "account_information_service_provider",
        ),
        (
            "ELECTRONIC_MONEY_INSTITUTION",
            "electronic_money_institution",
        ),
        (
            "EXEMPTED_ELECTRONIC_MONEY_INSTITUTION",
            "exempted_electronic_money_institution",
        ),
        ("INVESTMENT_FIRM", "investment_firm"),
        (
            "CRYPTO_ASSET_SERVICE_PROVIDER",
            "crypto-asset_service_provider",
        ),
        (
            "ISSUER_OF_ASSET_REFERENCED_TOKENS",
            "issuer_of_asset-referenced_tokens",
        ),
        (
            "CENTRAL_SECURITIES_DEPOSITORY",
            "central_securities_depository",
        ),
        ("CENTRAL_COUNTERPARTY", "central_counterparty"),
        ("TRADING_VENUE", "trading_venue"),
        ("TRADE_REPOSITORY", "trade_repository"),
        (
            "MANAGER_OF_ALTERNATIVE_INVESTMENT_FUND",
            "manager_of_alternative_investment_fund",
        ),
        ("MANAGEMENT_COMPANY", "management_company"),
        (
            "DATA_REPORTING_SERVICE_PROVIDER",
            "data_reporting_service_provider",
        ),
        (
            "INSTITUTION_FOR_OCCUPATIONAL_RETIREMENT_PROVISION",
            "institution_for_occupational_retirement_provision",
        ),
        ("CREDIT_RATING_AGENCY_RE", "credit_rating_agency"),
        (
            "ADMINISTRATOR_OF_CRITICAL_BENCHMARKS",
            "administrator_of_critical_benchmarks",
        ),
        (
            "CROWDFUNDING_SERVICE_PROVIDER",
            "crowdfunding_service_provider",
        ),
        ("SECURITISATION_REPOSITORY", "securitisation_repository"),
    ],
);

/// Field 1.15, reporting currency: `rptngCurrency`.
pub(super) const CURRENCIES: ValueTable = table(
    "1.15",
    &[
        ("EUR", "EUR"),
        ("BGN", "BGN"),
        ("CZK", "CZK"),
        ("DKK", "DKK"),
        ("HUF", "HUF"),
        ("PLN", "PLN"),
        ("RON", "RON"),
        ("ISK", "ISK"),
        ("CHF", "CHF"),
        ("NOK", "NOK"),
        ("SEK", "SEK"),
    ],
);

/// Field 2.5, classification criteria: `incidentClassCriteria`.
pub(super) const CRITERIA: ValueTable = table(
    "2.5",
    &[
        (
            "CLIENTS_FINANCIAL_COUNTERPARTS_AND_TRANSACTIONS_AFFECTED",
            "clients_financial_counterparts_and_transactions_affected",
        ),
        ("REPUTATIONAL_IMPACT", "reputational_impact"),
        ("SERVICE_DOWNTIME", "duration_and_service_downtime"),
        ("GEOGRAPHICAL_SPREAD", "geographical_spread"),
        ("DATA_LOSSES", "data_losses"),
        ("CRITICAL_SERVICE", "critical_services_affected"),
        ("ECONOMIC_IMPACT", "economic_impact"),
    ],
);

/// Field 2.6, member states of the geographical spread:
/// `incidentMatThresholdGeoSpread`. The states of the EEA only.
pub(super) const COUNTRIES: ValueTable = table(
    "2.6",
    &[
        ("AT", "AT"),
        ("BE", "BE"),
        ("BG", "BG"),
        ("CY", "CY"),
        ("CZ", "CZ"),
        ("DE", "DE"),
        ("DK", "DK"),
        ("EE", "EE"),
        ("ES", "ES"),
        ("FI", "FI"),
        ("FR", "FR"),
        ("GR", "GR"),
        ("HR", "HR"),
        ("HU", "HU"),
        ("IE", "IE"),
        ("IS", "IS"),
        ("IT", "IT"),
        ("LI", "LI"),
        ("LT", "LT"),
        ("LU", "LU"),
        ("LV", "LV"),
        ("MT", "MT"),
        ("NL", "NL"),
        ("NO", "NO"),
        ("PL", "PL"),
        ("PT", "PT"),
        ("RO", "RO"),
        ("SE", "SE"),
        ("SI", "SI"),
        ("SK", "SK"),
    ],
);

/// Field 2.7, discovery of the incident: `incidentDiscovery`.
pub(super) const DISCOVERY: ValueTable = table(
    "2.7",
    &[
        ("IT_SECURITY", "it_security"),
        ("STAFF", "staff"),
        ("INTERNAL_AUDIT", "internal_audit"),
        ("EXTERNAL_AUDIT", "external_audit"),
        ("CLIENTS", "clients"),
        ("FINANCIAL_COUNTERPARTS", "financial_counterparts"),
        ("THIRD_PARTY_PROVIDER", "third-party_provider"),
        ("ATTACKER", "attacker"),
        ("MONITORING_SYSTEMS", "monitoring_systems"),
        (
            "AUTHORITY_AGENCY_LAW_ENFORCEMENT_BODY",
            "authority_agency_law_enforcement_body",
        ),
        ("OTHER", "other"),
    ],
);

/// Field 3.12, whether the numbers are actual or estimates:
/// `impactNumbersOrEstimates`.
pub(super) const NUMBERS_ACTUAL_OR_ESTIMATE: ValueTable = table(
    "3.12",
    &[
        (
            "ACTUAL_FIGURES_FOR_CLIENTS_AFFECTED",
            "actual_figures_for_clients_affected",
        ),
        (
            "ACTUAL_FIGURES_FOR_FINANCIAL_COUNTERPARTS_AFFECTED",
            "actual_figures_for_financial_counterparts_affected",
        ),
        (
            "ACTUAL_FIGURES_FOR_TRANSACTIONS_AFFECTED",
            "actual_figures_for_transactions_affected",
        ),
        (
            "ESTIMATES_FOR_CLIENTS_AFFECTED",
            "estimates_for_clients_affected",
        ),
        (
            "ESTIMATES_FOR_FINANCIAL_COUNTERPARTS_AFFECTED",
            "estimates_for_financial_counterparts_affected",
        ),
        (
            "ESTIMATES_FOR_TRANSACTIONS_AFFECTED",
            "estimates_for_transactions_affected",
        ),
        ("NO_IMPACT_ON_CLIENTS", "no_impact_on_clients"),
        (
            "NO_IMPACT_ON_FINANCIAL_COUNTERPARTS",
            "no_impact_on_financial_counterparts",
        ),
        ("NO_IMPACT_ON_TRANSACTIONS", "no_impact_on_transactions"),
    ],
);

/// Field 3.13, reputational impact: `impactReputation`.
pub(super) const REPUTATIONAL_IMPACT: ValueTable = table(
    "3.13",
    &[
        (
            "REFLECTED_IN_THE_MEDIA",
            "the_major_ict-related_incident_has_been_reflected_in_the_media",
        ),
        (
            "REPETITIVE_COMPLAINTS",
            "the_major_ict-related_incident_has_resulted_in_repetitive_complaints_from_different_clients_or_financial_counterparts_on_client-facing_services_or_critical_business_relationships",
        ),
        (
            "UNABLE_TO_MEET_REGULATORY_REQUIREMENTS",
            "the_financial_entity_will_not_be_able_to_or_is_likely_not_to_be_able_to_meet_regulatory_requirements_as_a_result_of_the_major_ict-related_incident",
        ),
        (
            "LIKELY_TO_LOSE_CLIENTS_OR_FINANCIAL_COUNTERPARTS",
            "the_financial_entity_will_or_is_likely_to_lose_clients_or_financial_counterparts_with_a_material_impact_on_its_business_as_a_result_of_the_major_ict-related_incident",
        ),
    ],
);

/// Field 3.17, whether duration and downtime are actual or estimates:
/// `downtimeActualsOrEstimates`.
pub(super) const DURATION_ACTUAL_OR_ESTIMATE: ValueTable = table(
    "3.17",
    &[
        ("ACTUAL_FIGURES", "actual_figures"),
        ("ESTIMATES", "estimates"),
        (
            "ACTUAL_FIGURES_AND_ESTIMATES",
            "actual_figures_and_estimates",
        ),
        ("NO_INFORMATION_AVAILABLE", "no_information_available"),
    ],
);

/// Field 3.18, types of impact in the member states:
/// `memberStatesImpactType`.
pub(super) const MEMBER_STATE_IMPACT: ValueTable = table(
    "3.18",
    &[
        ("CLIENTS", "clients"),
        ("FINANCIAL_COUNTERPARTS", "financial_counterparts"),
        ("BRANCH_OF_THE_FINANCIAL_ENTITY", "branch_of_the_financial_entity"),
        (
            "FINANCIAL_ENTITIES_WITHIN_THE_GROUP",
            "financial_entities_within_the_group_carrying_out_activities_in_the_respective_member_state",
        ),
        ("FINANCIAL_MARKET_INFRASTRUCTURE", "financial_market_infrastructure"),
        (
            "THIRD_PARTY_PROVIDERS",
            "third-party_providers_that_may_be_common_to_other_financial_entities",
        ),
    ],
);

/// Field 3.20, data losses: `incidentMatThresholdDataLoss`.
pub(super) const DATA_LOSSES: ValueTable = table(
    "3.20",
    &[
        ("AVAILABILITY", "availability"),
        ("AUTHENTICITY", "authenticity"),
        ("INTEGRITY", "integrity"),
        ("CONFIDENTIALITY", "confidentiality"),
    ],
);

/// Field 3.23, type of the incident: `incidentType`.
pub(super) const INCIDENT_TYPES: ValueTable = table(
    "3.23",
    &[
        ("CYBER_SECURITY_RELATED", "cybersecurity-related"),
        ("PROCESS_FAILURE", "process_failure"),
        ("SYSTEM_FAILURE", "system_failure"),
        ("EXTERNAL_EVENT", "external_event"),
        ("PAYMENT_RELATED", "payment-related"),
        ("OTHER", "other"),
    ],
);

/// Field 3.25, threats and techniques: `threatsAndTechniques`.
pub(super) const THREAT_TECHNIQUES: ValueTable = table(
    "3.25",
    &[
        (
            "SOCIAL_ENGINEERING",
            "social_engineering_including_phishing",
        ),
        ("D_DOS", "ddos"),
        ("IDENTITY_THEFT", "identity_theft"),
        (
            "DATA_ENCRYPTION",
            "data_encryption_for_impact_including_ransomware",
        ),
        ("RESOURCE_HIJACKING", "resource_hijacking"),
        (
            "DATA_EXFILTRATION",
            "data_exfiltration_and_manipulation_including_identity_theft",
        ),
        ("DATA_DESTRUCTION", "data_destruction"),
        ("DEFACEMENT", "defacement"),
        ("SUPPLY_CHAIN_ATTACK", "supply-chain_attack"),
        ("OTHER", "other"),
    ],
);

/// Field 3.28, affected infrastructure components:
/// `affectedInfraComponents`.
pub(super) const INFRASTRUCTURE: ValueTable = table(
    "3.28",
    &[
        ("YES", "yes"),
        ("NO", "no"),
        ("INFORMATION_NOT_AVAILABLE", "information_not_available"),
    ],
);

/// Field 3.30, impact on the financial interest of clients:
/// `impactFinancialInterests`.
pub(super) const FINANCIAL_INTEREST: ValueTable = table(
    "3.30",
    &[
        ("YES", "yes"),
        ("NO", "no"),
        ("INFORMATION_NOT_AVAILABLE", "information_not_available"),
    ],
);

/// Field 3.31, reporting to other authorities: `otherAuthoritiesReporting`.
pub(super) const OTHER_AUTHORITIES: ValueTable = table(
    "3.31",
    &[
        ("POLICE_LAW_ENFORCEMENT", "police_law_enforcement"),
        ("CSIRT", "csirt"),
        ("DATA_PROTECTION_AUTHORITY", "data_protection_authority"),
        (
            "NATIONAL_CYBERSECURITY_AGENCY",
            "national_cybersecurity_agency",
        ),
        ("NONE", "none"),
        ("OTHER", "other"),
    ],
);

/// Field 4.1, high-level root causes: `incidentHighLevelRootCause`.
pub(super) const ROOT_CAUSES_HIGH_LEVEL: ValueTable = table(
    "4.1",
    &[
        ("MALICIOUS_ACTIONS", "malicious_actions"),
        ("PROCESS_FAILURE", "process_failure"),
        ("SYSTEM_FAILURE_MALFUNCTION", "system_failure_malfunction"),
        ("HUMAN_ERROR", "human_error"),
        ("EXTERNAL_EVENT", "external_event"),
    ],
);

/// Field 4.2, detailed root causes: `incidentDetailedRootCause`. The CSSF
/// shortens the high-level cause to two letters (`MA`, `PF`, `SF`, `HE`,
/// `EE`).
pub(super) const ROOT_CAUSES_DETAILED: ValueTable = table(
    "4.2",
    &[
        (
            "MA_DELIBERATE_INTERNAL_ACTIONS",
            "malicious_actions_deliberate_internal_actions",
        ),
        (
            "MA_DELIBERATE_PHYSICAL_DAMAGE_MANIPULATION_THEFT",
            "malicious_actions_deliberate_physical_damage_manipulation_theft",
        ),
        (
            "MA_FRAUDULENT_ACTIONS",
            "malicious_actions_fraudulent_actions",
        ),
        (
            "PF_MONITORING_AND_CONTROL",
            "process_failure_insufficient_monitoring_or_failure_of_monitoring_and_control",
        ),
        (
            "PF_INSUFFICIENT_UNCLEAR_ROLES_AND_RESPONSIBILITIES",
            "process_failure_insufficient_unclear_roles_and_responsibilities",
        ),
        (
            "PF_ICT_RISK_MANAGEMENT",
            "process_failure_ICT_risk_management_process_failure",
        ),
        (
            "PF_ICT_OPERATIONS_AND_ICT_SECURITY_OPERATIONS",
            "process_failure_insufficient_or_failure_of_ict_operations_and_ict_security_operations",
        ),
        (
            "PF_ICT_PROJECT_MANAGEMENT",
            "process_failure_insufficient_or_failure_of_ict_project_management",
        ),
        (
            "PF_INTERNAL_POLICIES_PROCEDURES_AND_DOCUMENTATION",
            "process_failure_inadequacy_of_internal_policies_procedures_and_documentation",
        ),
        (
            "PF_ICT_SYSTEMS_ACQUISITION_DEVELOPMENT_AND_MAINTENANCE",
            "process_failure_inadequate_ict_systems_acquisition_development_and_maintenance",
        ),
        ("PF_OTHER", "process_failure_other"),
        (
            "SF_HARDWARE_CAPACITY_AND_PERFORMANCE",
            "system_failure_hardware_capacity_and_performance",
        ),
        (
            "SF_HARDWARE_MAINTENANCE",
            "system_failure_hardware_maintenance",
        ),
        (
            "SF_HARDWARE_OBSOLESCENCE_AGEING",
            "system_failure_hardware_obsolescence_ageing",
        ),
        (
            "SF_SOFTWARE_COMPATIBILITY_CONFIGURATION",
            "system_failure_software_compatibility_configuration",
        ),
        (
            "SF_SOFTWARE_PERFORMANCE",
            "system_failure_software_performance",
        ),
        (
            "SF_NETWORK_CONFIGURATION",
            "system_failure_network_configuration",
        ),
        ("SF_PHYSICAL_DAMAGE", "system_failure_physical_damage"),
        ("SF_OTHER", "system_failure_other"),
        ("HE_OMISSION", "human_error_omission"),
        ("HE_MISTAKE", "human_error_mistake"),
        ("HE_SKILLS_AND_KNOWLEDGE", "human_error_skills_knowledge"),
        (
            "HE_INADEQUATE_HUMAN_RESOURCES",
            "human_error_inadequate_human_resources",
        ),
        ("HE_MISCOMMUNICATION", "human_error_miscommunication"),
        ("HE_OTHER", "human_error_other"),
        (
            "EE_NATURAL_DISASTERS_FORCE_MAJEURE",
            "external_event_natural_disasters_force_majeure",
        ),
        (
            "EE_THIRD_PARTY_FAILURES",
            "external_event_third-party_failures",
        ),
        ("EE_OTHER", "external_event_other"),
    ],
);

/// Field 4.3, additional root causes: `incidentAdditionalRootCause`.
pub(super) const ROOT_CAUSES_ADDITIONAL: ValueTable = table(
    "4.3",
    &[
        (
            "MONITORING_OF_POLICY_ADHERENCE",
            "monitoring_of_policy_adherence",
        ),
        (
            "MONITORING_OF_THIRDPARTY_SERVICE_PROVIDERS",
            "monitoring_of_third-party_service_providers",
        ),
        (
            "MONITORING_AND_VERIFICATION_OF_REMEDIATION_OF_VULNERABILITIES",
            "monitoring_and_verification_of_remediation_of_vulnerabilities",
        ),
        (
            "IDENTITY_AND_ACCESS_MANAGEMENT",
            "identity_and_access_management",
        ),
        ("ENCRYPTION_AND_CRYPTOGRAPHY", "encryption_and_cryptography"),
        ("LOGGING", "logging"),
        (
            "FAILURE_IN_DEFINING_ACCURATE_RISK_TOLERANCE_LEVELS",
            "failure_in_specifying_accurate_risk_tolerance_levels",
        ),
        (
            "INSUFFICIENT_VULNERABILITY_AND_THREAT_ASSESSMENTS",
            "insufficient_vulnerability_and_threat_assessments",
        ),
        (
            "INADEQUATE_RISK_TREATMENT_MEASURES",
            "inadequate_risk_treatment_measures",
        ),
        (
            "POOR_MANAGEMENT_OF_RESIDUAL_ICT_RISKS",
            "poor_management_of_residual_ict_risks",
        ),
        (
            "VULNERABILITY_AND_PATCH_MANAGEMENT",
            "vulnerability_and_patch_management",
        ),
        ("CHANGE_MANAGEMENT", "change_management"),
        (
            "CAPACITY_AND_PERFORMANCE_MANAGEMENT",
            "capacity_and_performance_management",
        ),
        (
            "ICT_ASSET_MANAGEMENT_AND_INFORMATION_CLASSIFICATION",
            "ict_asset_management_and_information_classification",
        ),
        ("BACKUP_AND_RESTORE", "backup_and_restore"),
        ("ERROR_HANDLING", "error_handling"),
        (
            "INADEQUATE_ICT_SYSTEMS_ACQUISITION_DEVELOPMENT_AND_MAINTENANCE",
            "inadequate_ict_systems_acquisition_development_and_maintenance",
        ),
        (
            "INSUFFICIENT_AND_OR_FAILURE_OF_SOFTWARE_TESTING",
            "insufficient_or_failure_of_software_testing",
        ),
    ],
);

/// The value tables of the CSSF, in the order of the fields.
pub const CSSF_VALUES: &[&ValueTable] = &[
    &ENTITY_TYPES,
    &CURRENCIES,
    &CRITERIA,
    &COUNTRIES,
    &DISCOVERY,
    &NUMBERS_ACTUAL_OR_ESTIMATE,
    &REPUTATIONAL_IMPACT,
    &DURATION_ACTUAL_OR_ESTIMATE,
    &MEMBER_STATE_IMPACT,
    &DATA_LOSSES,
    &INCIDENT_TYPES,
    &THREAT_TECHNIQUES,
    &INFRASTRUCTURE,
    &FINANCIAL_INTEREST,
    &OTHER_AUTHORITIES,
    &ROOT_CAUSES_HIGH_LEVEL,
    &ROOT_CAUSES_DETAILED,
    &ROOT_CAUSES_ADDITIONAL,
];
