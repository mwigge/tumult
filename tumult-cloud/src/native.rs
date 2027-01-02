//! Native dispatch — [`NativeExecutor`] implementation for `tumult-cloud`.
//!
//! Routes `tumult-cloud.<function>` calls to the AWS, Azure, and GCP
//! connectors. Credentials are resolved from the standard provider environment
//! chains and validated *before* any network call, so a missing credential
//! fails fast with the exact variable name rather than a connection error.

use tumult_plugin::native::{arg_opt_str, arg_str, NativeArgs, NativeError, NativeExecutor};
use tumult_plugin::Layer;

use crate::aws::{Ec2Client, FisClient};
use crate::azure::ChaosClient;
use crate::creds::{azure_token_from_env, gcp_token_from_env, region_from_env, AwsCredentials};
use crate::gcp::ComputeClient;

/// The functions of [`FUNCTIONS`] that only read the state of an experiment.
const PROBES: &[&str] = &["aws_fis_experiment_status", "azure_chaos_status"];

/// Functions `tumult-cloud` provides to the experiment runner.
pub(crate) const FUNCTIONS: &[&str] = &[
    "aws_fis_start_experiment",
    "aws_fis_stop_experiment",
    "aws_fis_experiment_status",
    "aws_ec2_stop_instance",
    "aws_ec2_terminate_instance",
    "azure_chaos_start",
    "azure_chaos_cancel",
    "azure_chaos_status",
    "gcp_compute_stop_instance",
];

/// Convert a connector [`CloudError`](crate::error::CloudError) into a
/// [`NativeError`].
fn exec_err(e: crate::error::CloudError) -> NativeError {
    NativeError::execution(e)
}

/// FIS states in which an experiment still has to be stopped.
const ACTIVE_FIS_STATES: &[&str] = &["pending", "initiating", "running"];

/// What a FIS stop or status step is about.
///
/// FIS gives an experiment its id when it starts, so an experiment file
/// cannot know it. A step that names no id names the template instead, and
/// means the experiments FIS lists for it: that holds in any process, also
/// in the one that runs the rollback of a run after a crash.
enum FisSubject<'a> {
    /// The experiment with this id.
    Experiment(&'a str),
    /// The experiments of this template.
    Template(&'a str),
}

impl<'a> FisSubject<'a> {
    /// The `experiment_id` a step names, or else its `experiment_template_id`.
    fn of(args: &'a NativeArgs) -> Result<Self, NativeError> {
        if let Some(id) = arg_opt_str(args, "experiment_id")? {
            return Ok(Self::Experiment(id));
        }
        if let Some(template) = arg_opt_str(args, "experiment_template_id")? {
            return Ok(Self::Template(template));
        }
        Err(NativeError::MissingArgument {
            argument: "experiment_id or experiment_template_id".into(),
        })
    }
}

/// Stop every experiment of `template` that is pending, initiating or
/// running, whoever started it. With none, nothing is sent: a rollback is
/// safe to run twice. A stop FIS refuses does not keep the others running:
/// every one is tried, and the refused ones are the error.
async fn stop_fis_template(client: &FisClient, template: &str) -> Result<String, NativeError> {
    let experiments = client.list_experiments(template).await.map_err(exec_err)?;
    let mut stopped = Vec::new();
    let mut refused = Vec::new();
    for experiment in experiments
        .iter()
        .filter(|experiment| ACTIVE_FIS_STATES.contains(&experiment.state.status.as_str()))
    {
        match client.stop_experiment(&experiment.id).await {
            Ok(summary) => stopped.push(summary),
            Err(error) => refused.push(format!("{}: {error}", experiment.id)),
        }
    }
    if !refused.is_empty() {
        let message = format!(
            "could not stop FIS experiment {} of template {template}; the others: {}",
            refused.join("; "),
            if stopped.is_empty() {
                "none".to_owned()
            } else {
                stopped.join("; ")
            }
        );
        return Err(NativeError::Failed(message));
    }
    if stopped.is_empty() {
        return Ok(format!(
            "no FIS experiment of template {template} is pending, initiating or running; nothing to stop"
        ));
    }
    Ok(stopped.join("; "))
}

/// The status of the newest experiment of `template`, in any state. A
/// template with no experiment is an error: the probe found nothing to
/// measure.
async fn fis_template_status(client: &FisClient, template: &str) -> Result<String, NativeError> {
    let experiments = client.list_experiments(template).await.map_err(exec_err)?;
    let Some(newest) = experiments
        .iter()
        .max_by(|a, b| a.creation_time.total_cmp(&b.creation_time))
    else {
        return Err(NativeError::Failed(format!(
            "FIS lists no experiment of template {template}"
        )));
    };
    client.experiment_status(&newest.id).await.map_err(exec_err)
}

/// [`NativeExecutor`] for the `tumult-cloud` connectors.
pub struct CloudExecutor;

#[async_trait::async_trait(?Send)]
impl NativeExecutor for CloudExecutor {
    fn name(&self) -> &'static str {
        "tumult-cloud"
    }

    /// A terminated instance and its disks are gone.
    fn listed_on_a_service(&self) -> &'static [&'static str] {
        &["aws_ec2_terminate_instance"]
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn probes(&self) -> &'static [&'static str] {
        PROBES
    }

    fn layer(&self, function: &str, _args: &NativeArgs) -> Option<Layer> {
        // They ask how the fault stands, not the service.
        self.is_probe(function).then_some(Layer::Nothing)
    }

    fn arguments(&self, function: &str) -> &'static [tumult_plugin::native::NativeArgument] {
        crate::parts::declared(function)
    }

    fn malformed_argument(&self, function: &str, args: &NativeArgs) -> Option<&'static str> {
        crate::parts::refused_argument(function, args)
    }

    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        // Validate the function name before touching arguments or credentials,
        // so typos fail with the available-function list.
        if !FUNCTIONS.contains(&function) {
            return Err(NativeError::unknown_function(
                self.name(),
                function,
                FUNCTIONS,
            ));
        }

        match function {
            "aws_fis_start_experiment" => {
                let template = arg_str(args, "experiment_template_id")?;
                let client = fis_client(args)?;
                client.start_experiment(template).await.map_err(exec_err)
            }
            "aws_fis_stop_experiment" => {
                let subject = FisSubject::of(args)?;
                let client = fis_client(args)?;
                match subject {
                    FisSubject::Experiment(id) => {
                        client.stop_experiment(id).await.map_err(exec_err)
                    }
                    FisSubject::Template(template) => stop_fis_template(&client, template).await,
                }
            }
            "aws_fis_experiment_status" => {
                let subject = FisSubject::of(args)?;
                let client = fis_client(args)?;
                match subject {
                    FisSubject::Experiment(id) => {
                        client.experiment_status(id).await.map_err(exec_err)
                    }
                    FisSubject::Template(template) => fis_template_status(&client, template).await,
                }
            }
            "aws_ec2_stop_instance" => {
                let instance = arg_str(args, "instance_id")?;
                let client = ec2_client(args)?;
                client.stop_instance(instance).await.map_err(exec_err)
            }
            "aws_ec2_terminate_instance" => {
                let instance = arg_str(args, "instance_id")?;
                let client = ec2_client(args)?;
                client.terminate_instance(instance).await.map_err(exec_err)
            }
            "azure_chaos_start" => {
                let (sub, rg, exp) = azure_args(args)?;
                azure_client()?.start(sub, rg, exp).await.map_err(exec_err)
            }
            "azure_chaos_cancel" => {
                let (sub, rg, exp) = azure_args(args)?;
                azure_client()?.cancel(sub, rg, exp).await.map_err(exec_err)
            }
            "azure_chaos_status" => {
                let (sub, rg, exp) = azure_args(args)?;
                azure_client()?.status(sub, rg, exp).await.map_err(exec_err)
            }
            "gcp_compute_stop_instance" => {
                let project = arg_str(args, "project")?;
                let zone = arg_str(args, "zone")?;
                let instance = arg_str(args, "instance")?;
                let token = gcp_token_from_env().map_err(exec_err)?;
                ComputeClient::new(token)
                    .stop_instance(project, zone, instance)
                    .await
                    .map_err(exec_err)
            }
            _ => Err(NativeError::unknown_function(
                self.name(),
                function,
                FUNCTIONS,
            )),
        }
    }
}

/// The endpoint set for one AWS service, if any.
///
/// `AWS_ENDPOINT_URL_<SERVICE>` is the variable the AWS command line and the
/// AWS SDKs read: a VPC interface endpoint, or a local stand-in for the
/// service.
fn endpoint_override(service: &str) -> Option<String> {
    std::env::var(format!("AWS_ENDPOINT_URL_{service}")).ok()
}

/// Build an FIS client from the region argument/environment and AWS creds.
fn fis_client(args: &NativeArgs) -> Result<FisClient, NativeError> {
    let region = region_from_env(arg_opt_str(args, "region")?).map_err(exec_err)?;
    let creds = AwsCredentials::from_env().map_err(exec_err)?;
    let Some(endpoint) = endpoint_override("FIS") else {
        return Ok(FisClient::new(region, creds));
    };
    Ok(FisClient::with_endpoint(endpoint, region, creds))
}

/// Build an EC2 client from the region argument/environment and AWS creds.
fn ec2_client(args: &NativeArgs) -> Result<Ec2Client, NativeError> {
    let region = region_from_env(arg_opt_str(args, "region")?).map_err(exec_err)?;
    let creds = AwsCredentials::from_env().map_err(exec_err)?;
    let Some(endpoint) = endpoint_override("EC2") else {
        return Ok(Ec2Client::new(region, creds));
    };
    Ok(Ec2Client::with_endpoint(endpoint, region, creds))
}

/// Build an Azure Chaos Studio client from the ambient bearer token.
fn azure_client() -> Result<ChaosClient, NativeError> {
    let token = azure_token_from_env().map_err(exec_err)?;
    Ok(ChaosClient::new(token))
}

/// Extract the `(subscription, resource_group, experiment_id)` triple shared by
/// the Azure Chaos functions.
fn azure_args(args: &NativeArgs) -> Result<(&str, &str, &str), NativeError> {
    let sub = arg_str(args, "subscription")?;
    let rg = arg_str(args, "resource_group")?;
    let exp = arg_str(args, "experiment_id")?;
    Ok((sub, rg, exp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_probe_says_where_it_looks_from_and_an_action_does_not() {
        let args = NativeArgs::new();
        for function in CloudExecutor.functions() {
            let layer = CloudExecutor
                .is_probe(function)
                .then_some(tumult_plugin::Layer::Nothing);
            assert_eq!(CloudExecutor.layer(function, &args), layer, "{function}");
        }
    }

    #[test]
    fn a_service_starts_these_functions_only_under_an_entry_of_its_operator() {
        assert_eq!(
            CloudExecutor.listed_on_a_service(),
            ["aws_ec2_terminate_instance"]
        );
    }

    #[test]
    fn metadata_names_plugin_and_functions() {
        let executor = CloudExecutor;
        assert_eq!(executor.name(), "tumult-cloud");
        assert!(executor.functions().contains(&"aws_fis_start_experiment"));
        assert!(executor.functions().contains(&"azure_chaos_start"));
        assert!(executor.functions().contains(&"gcp_compute_stop_instance"));
    }

    #[test]
    fn the_executor_tells_the_arguments_of_each_function() {
        for function in CloudExecutor.functions() {
            assert!(!CloudExecutor.arguments(function).is_empty(), "{function}");
        }
    }

    #[test]
    fn the_two_status_functions_are_probes() {
        assert_eq!(
            CloudExecutor.probes(),
            ["aws_fis_experiment_status", "azure_chaos_status"]
        );
    }

    #[tokio::test]
    async fn unknown_function_is_rejected() {
        let err = CloudExecutor
            .execute("nuke_everything", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::UnknownFunction { .. }),
            "expected UnknownFunction, got: {err:?}"
        );
        assert!(err.to_string().contains("aws_fis_start_experiment"));
    }

    #[tokio::test]
    async fn missing_template_id_is_typed_error_before_network() {
        let err = CloudExecutor
            .execute("aws_fis_start_experiment", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::MissingArgument { .. }),
            "expected MissingArgument, got: {err:?}"
        );
        assert!(err.to_string().contains("experiment_template_id"));
    }

    #[tokio::test]
    async fn missing_instance_id_is_typed_error_before_network() {
        let err = CloudExecutor
            .execute("aws_ec2_stop_instance", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("instance_id"));
    }

    #[tokio::test]
    async fn azure_missing_subscription_is_typed_error_before_network() {
        let args = NativeArgs::from([("experiment_id".into(), serde_json::json!("exp"))]);
        let err = CloudExecutor
            .execute("azure_chaos_start", &args)
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("subscription"));
    }

    #[tokio::test]
    async fn azure_missing_resource_group_is_typed_error_for_all_functions() {
        let args = NativeArgs::from([
            ("subscription".into(), serde_json::json!("sub1")),
            ("experiment_id".into(), serde_json::json!("exp1")),
        ]);
        for function in [
            "azure_chaos_start",
            "azure_chaos_cancel",
            "azure_chaos_status",
        ] {
            let err = CloudExecutor.execute(function, &args).await.unwrap_err();
            assert!(
                matches!(err, NativeError::MissingArgument { .. }),
                "{function}: expected MissingArgument, got: {err:?}"
            );
            assert!(
                err.to_string().contains("resource_group"),
                "{function}: {err}"
            );
        }
    }

    #[tokio::test]
    async fn azure_missing_experiment_id_is_typed_error_for_all_functions() {
        let args = NativeArgs::from([
            ("subscription".into(), serde_json::json!("sub1")),
            ("resource_group".into(), serde_json::json!("rg1")),
        ]);
        for function in [
            "azure_chaos_start",
            "azure_chaos_cancel",
            "azure_chaos_status",
        ] {
            let err = CloudExecutor.execute(function, &args).await.unwrap_err();
            assert!(
                matches!(err, NativeError::MissingArgument { .. }),
                "{function}: expected MissingArgument, got: {err:?}"
            );
            assert!(
                err.to_string().contains("experiment_id"),
                "{function}: {err}"
            );
        }
    }

    #[test]
    fn the_plugin_names_the_argument_whose_value_is_out_of_its_form() {
        let args = NativeArgs::from([
            (
                "subscription".into(),
                serde_json::json!("00000000-0000-0000-0000-000000000000"),
            ),
            ("resource_group".into(), serde_json::json!("rg/../x")),
            ("experiment_id".into(), serde_json::json!("exp1")),
        ]);
        assert_eq!(
            CloudExecutor.malformed_argument("azure_chaos_cancel", &args),
            Some("resource_group")
        );
        let fine = NativeArgs::from([("instance_id".into(), serde_json::json!("i-0123abcd"))]);
        assert_eq!(
            CloudExecutor.malformed_argument("aws_ec2_stop_instance", &fine),
            None
        );
    }

    #[tokio::test]
    async fn gcp_missing_project_is_typed_error_before_network() {
        let err = CloudExecutor
            .execute("gcp_compute_stop_instance", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("project"));
    }

    #[tokio::test]
    async fn gcp_missing_zone_is_typed_error_before_network() {
        let args = NativeArgs::from([("project".into(), serde_json::json!("proj"))]);
        let err = CloudExecutor
            .execute("gcp_compute_stop_instance", &args)
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("zone"));
    }

    #[tokio::test]
    async fn gcp_missing_instance_is_typed_error_before_network() {
        let args = NativeArgs::from([
            ("project".into(), serde_json::json!("proj")),
            ("zone".into(), serde_json::json!("us-central1-a")),
        ]);
        let err = CloudExecutor
            .execute("gcp_compute_stop_instance", &args)
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("instance"));
    }

    #[tokio::test]
    async fn fis_stop_missing_experiment_and_template_is_typed_error_before_network() {
        let err = CloudExecutor
            .execute("aws_fis_stop_experiment", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("experiment_id"), "{err}");
        assert!(err.to_string().contains("experiment_template_id"), "{err}");
    }

    #[tokio::test]
    async fn fis_status_missing_experiment_and_template_is_typed_error_before_network() {
        let err = CloudExecutor
            .execute("aws_fis_experiment_status", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("experiment_id"), "{err}");
        assert!(err.to_string().contains("experiment_template_id"), "{err}");
    }

    #[tokio::test]
    async fn ec2_terminate_missing_instance_id_is_typed_error_before_network() {
        let err = CloudExecutor
            .execute("aws_ec2_terminate_instance", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert!(err.to_string().contains("instance_id"));
    }

    #[tokio::test]
    async fn an_id_that_is_not_text_names_the_value_given_before_network() {
        for (function, key) in [
            ("aws_fis_stop_experiment", "experiment_id"),
            ("aws_fis_experiment_status", "experiment_template_id"),
            ("aws_ec2_stop_instance", "instance_id"),
        ] {
            let args = NativeArgs::from([(key.into(), serde_json::json!(42))]);
            let err = CloudExecutor.execute(function, &args).await.unwrap_err();
            assert!(
                matches!(err, NativeError::InvalidArgument { .. }),
                "{function}: expected InvalidArgument, got: {err:?}"
            );
            assert_eq!(
                err.to_string(),
                format!("argument `{key}`: expected text, got 42"),
                "{function}"
            );
        }
    }

    #[test]
    fn a_region_that_is_not_text_is_refused_and_not_read_from_the_environment() {
        let args = NativeArgs::from([("region".into(), serde_json::json!(["eu-north-1"]))]);
        let expected = "argument `region`: expected text, got a list";
        let Err(fis) = fis_client(&args) else {
            panic!("a region of the wrong type must be refused");
        };
        assert_eq!(fis.to_string(), expected);
        let Err(ec2) = ec2_client(&args) else {
            panic!("a region of the wrong type must be refused");
        };
        assert_eq!(ec2.to_string(), expected);
    }
}
