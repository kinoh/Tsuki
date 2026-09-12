mod activation_concept_graph;
mod app_state;
mod application;
mod cli;
mod clock;
mod commands;
mod config;
mod conversation_recall_projection;
mod conversation_recall_store;
mod db;
mod debug_api;
mod event;
mod event_store;
mod execution_store;
mod input_ingress;
mod llm;
mod mcp;
mod mcp_trigger_concepts;
mod module_registry;
mod multimodal_embedding;
mod notification;
mod prompts;
mod provider_request_budget;
mod router_symbolizer;
mod scheduler;
mod server_app;
mod state;
mod tools;

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("ERROR: {}", err);
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    match cli::parse_cli_command()? {
        cli::CliCommand::Serve => {
            server_app::run_server().await;
            Ok(())
        }
        cli::CliCommand::Backfill { limit } => commands::backfill::run(limit).await,
        cli::CliCommand::BackfillConversationRecall { limit } => {
            commands::backfill_conversation_recall::run(limit).await
        }
        cli::CliCommand::InspectDecision { input_path } => {
            let input =
                application::thought_process_service::load_decision_component_input(&input_path)?;
            let inspection =
                application::thought_process_service::inspect_saved_decision_experiment(input)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&inspection)
                    .map_err(|err| format!("decision inspection serialization failed: {}", err))?
            );
            Ok(())
        }
        cli::CliCommand::InspectContributor { input_path } => {
            let input = application::thought_process_service::load_contributor_component_input(
                &input_path,
            )?;
            let inspection =
                application::thought_process_service::inspect_contributor_component(input)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&inspection).map_err(|err| {
                    format!("contributor inspection serialization failed: {}", err)
                })?
            );
            Ok(())
        }
        cli::CliCommand::InspectCognition { input_path } => {
            let input: application::thought_process_service::CognitionComponentInput =
                load_component_json(&input_path)?;
            print_component_json(&input)
        }
        cli::CliCommand::InspectActionExecution { input_path } => {
            let input: application::thought_process_service::ActionComponentInput =
                load_component_json(&input_path)?;
            print_component_json(&input)
        }
        cli::CliCommand::RunCognition { input_path } => {
            let input = load_component_json(&input_path)?;
            print_component_result(
                application::thought_process_service::execute_isolated_cognition_experiment(input),
            )
        }
        cli::CliCommand::RunActionExecution { input_path } => {
            let input = load_component_json(&input_path)?;
            print_component_result(
                application::thought_process_service::execute_isolated_action_experiment(input)
                    .await,
            )
        }
        cli::CliCommand::RunDecision {
            input_path,
            configuration,
        } => {
            let input =
                application::thought_process_service::load_decision_component_input(&input_path)?;
            let execution =
                application::thought_process_service::execute_saved_decision_experiment(
                    input,
                    component_experiment_config(configuration)?,
                )
                .await;
            print_component_result(execution)
        }
        cli::CliCommand::RunContributor {
            input_path,
            configuration,
        } => {
            let input = application::thought_process_service::load_contributor_component_input(
                &input_path,
            )?;
            let execution =
                application::thought_process_service::execute_saved_contributor_experiment(
                    input,
                    component_experiment_config(configuration)?,
                )
                .await;
            print_component_result(execution)
        }
    }
}

fn component_experiment_config(
    configuration: cli::ComponentExperimentCliConfig,
) -> Result<application::component_experiment_service::ComponentExperimentConfig, String> {
    use application::component_experiment_service::{
        AdapterInvocationLimit, ComponentExperimentConfig, ExperimentAdapterConfig,
    };

    let adapter = match configuration.adapter {
        cli::ComponentExperimentAdapterCli::Fixture { fixture_path } => {
            ExperimentAdapterConfig::Fixture {
                response: load_component_json(&fixture_path)?,
            }
        }
        cli::ComponentExperimentAdapterCli::ResponseApi {
            model,
            instructions,
            temperature,
            max_output_tokens,
            paid_provider_request_limit,
        } => ExperimentAdapterConfig::ResponseApi {
            model,
            instructions,
            temperature,
            max_output_tokens,
            paid_provider_request_limit,
        },
    };
    Ok(ComponentExperimentConfig {
        adapter,
        adapter_invocation_limit: AdapterInvocationLimit {
            limit: configuration.adapter_invocation_limit,
        },
    })
}

fn load_component_json<T: serde::de::DeserializeOwned>(
    path: &std::path::Path,
) -> Result<T, String> {
    let raw = std::fs::read_to_string(path).map_err(|error| {
        format!(
            "component JSON read failed: path={} error={error}",
            path.display()
        )
    })?;
    serde_json::from_str(&raw).map_err(|error| {
        format!(
            "component JSON parse failed: path={} error={error}",
            path.display()
        )
    })
}

fn print_component_json<T: serde::Serialize>(value: &T) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value)
            .map_err(|error| format!("component JSON serialization failed: {error}"))?
    );
    Ok(())
}

fn print_component_result<I: serde::Serialize, O: serde::Serialize>(
    result: application::component_experiment_service::ComponentExperimentEnvelope<I, O>,
) -> Result<(), String> {
    print_component_json(&result)?;
    match result.state {
        application::component_experiment_service::ComponentExperimentState::Completed => Ok(()),
        _ => Err(result
            .error
            .map(|error| error.message())
            .ok_or("component failure is missing its required error")?),
    }
}

#[cfg(test)]
mod assembly_tests {
    use super::*;

    #[test]
    fn cli_fixture_path_becomes_portable_embedded_response() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/component-experiments/decision-response.json");
        let expected: serde_json::Value = load_component_json(&path).unwrap();
        let configuration = component_experiment_config(cli::ComponentExperimentCliConfig {
            adapter: cli::ComponentExperimentAdapterCli::Fixture { fixture_path: path },
            adapter_invocation_limit: 1,
        })
        .unwrap();
        let value = serde_json::to_value(configuration).unwrap();
        assert_eq!(value["adapter"]["kind"], "fixture");
        assert_eq!(value["adapter"]["response"], expected);
        assert!(value["adapter"].get("fixture_path").is_none());
    }

    #[test]
    fn missing_cli_fixture_is_an_explicit_error_before_any_adapter_run() {
        let path =
            std::env::temp_dir().join(format!("tsuki-missing-fixture-{}", uuid::Uuid::new_v4()));
        let error = component_experiment_config(cli::ComponentExperimentCliConfig {
            adapter: cli::ComponentExperimentAdapterCli::Fixture {
                fixture_path: path.clone(),
            },
            adapter_invocation_limit: 1,
        })
        .unwrap_err();
        assert!(error.contains("component JSON read failed"));
        assert!(error.contains(path.to_str().unwrap()));
    }
}
