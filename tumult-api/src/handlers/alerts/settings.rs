//! Which labels of an alert name its service and its environment.

use std::collections::BTreeMap;

/// The setting for the labels that name the service of an alert.
const SERVICE_SETTING: &str = "KRONIKA_ALERT_SERVICE_LABELS";

/// The setting for the labels that name the environment of an alert.
const ENVIRONMENT_SETTING: &str = "KRONIKA_ALERT_ENVIRONMENT_LABELS";

const SERVICE_LABELS: [&str; 5] = ["service_name", "service", "deployment", "container", "job"];

const ENVIRONMENT_LABELS: [&str; 4] = [
    "environment",
    "env",
    "deployment_environment",
    "deployment_environment_name",
];

/// The labels to read, in order: the first one that says something counts.
/// A dot in a name reads as `_`, so `service.name` is `service_name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertLabels {
    service: Vec<String>,
    environment: Vec<String>,
}

impl Default for AlertLabels {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl AlertLabels {
    /// The labels of the two settings, each a list with commas. A setting
    /// that is not given has its default. An empty one names no label.
    #[must_use]
    pub fn new(service: Option<&str>, environment: Option<&str>) -> Self {
        Self {
            service: listed(service, &SERVICE_LABELS),
            environment: listed(environment, &ENVIRONMENT_LABELS),
        }
    }

    /// The labels that the environment of this process sets.
    #[must_use]
    pub fn from_env() -> Self {
        let service = std::env::var(SERVICE_SETTING).ok();
        let environment = std::env::var(ENVIRONMENT_SETTING).ok();
        Self::new(service.as_deref(), environment.as_deref())
    }

    /// The service that `labels` name.
    pub(super) fn service(&self, labels: &BTreeMap<&str, &str>) -> Option<String> {
        first_of(&self.service, labels)
    }

    /// The environment that `labels` name.
    pub(super) fn environment(&self, labels: &BTreeMap<&str, &str>) -> Option<String> {
        first_of(&self.environment, labels)
    }
}

/// The names in `setting`, or `default` when it is not given.
fn listed(setting: Option<&str>, default: &[&str]) -> Vec<String> {
    let Some(setting) = setting else {
        return default.iter().map(|name| (*name).to_owned()).collect();
    };
    setting
        .split(',')
        .filter_map(super::message::said)
        .map(|name| name.replace('.', "_"))
        .collect()
}

/// The value of the first of `names` that `labels` give a value to.
fn first_of(names: &[String], labels: &BTreeMap<&str, &str>) -> Option<String> {
    names.iter().find_map(|name| {
        labels
            .iter()
            .filter(|(label, _)| label.replace('.', "_") == *name)
            .find_map(|(_, value)| super::message::said(value))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_test_utils::EnvGuard;

    #[test]
    fn the_first_label_in_the_list_that_says_something_names_the_service() {
        let names = AlertLabels::default();
        let of = |labels: &[(&'static str, &'static str)]| {
            names.service(&labels.iter().copied().collect())
        };
        assert_eq!(
            of(&[("job", "scraper"), ("service", " checkout ")]).as_deref(),
            Some("checkout")
        );
        assert_eq!(
            of(&[("service", "a"), ("service.name", "b")]).as_deref(),
            Some("b")
        );
        assert_eq!(
            of(&[("service", " "), ("job", "scraper")]).as_deref(),
            Some("scraper")
        );
        assert_eq!(of(&[("pod", "checkout-1")]), None);
    }

    #[test]
    fn a_setting_takes_the_place_of_the_default_and_an_empty_one_names_no_label() {
        let mut env = EnvGuard::lock();
        env.remove(SERVICE_SETTING);
        env.remove(ENVIRONMENT_SETTING);
        assert_eq!(AlertLabels::from_env(), AlertLabels::default());

        env.set(SERVICE_SETTING, "app.name, team");
        env.set(ENVIRONMENT_SETTING, "");
        let names = AlertLabels::from_env();
        let labels = BTreeMap::from([("team", "shop"), ("service", "x"), ("env", "prod")]);
        assert_eq!(names.service(&labels).as_deref(), Some("shop"));
        assert_eq!(names.environment(&labels), None);
        let labels = BTreeMap::from([("team", "shop"), ("app_name", "cart")]);
        assert_eq!(names.service(&labels).as_deref(), Some("cart"));
    }
}
