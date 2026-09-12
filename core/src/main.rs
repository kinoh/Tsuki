mod activation_concept_graph;
mod app_state;
mod application;
mod cli;
mod clock;
mod commands;
mod config;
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
                application::thought_process_service::inspect_decision_component(input);
            println!(
                "{}",
                serde_json::to_string_pretty(&inspection)
                    .map_err(|err| format!("decision inspection serialization failed: {}", err))?
            );
            Ok(())
        }
        cli::CliCommand::RunDecision {
            input_path,
            adapter,
            paid_call_budget,
        } => {
            let input =
                application::thought_process_service::load_decision_component_input(&input_path)?;
            let adapter = match adapter {
                cli::DecisionAdapterCli::Fixture { fixture_path } => {
                    application::thought_process_service::ComponentAdapterConfig::Fixture {
                        fixture_path: fixture_path.display().to_string(),
                    }
                }
                cli::DecisionAdapterCli::ResponseApi {
                    model,
                    instructions,
                    temperature,
                    max_output_tokens,
                } => application::thought_process_service::ComponentAdapterConfig::ResponseApi {
                    model,
                    instructions,
                    temperature,
                    max_output_tokens,
                },
            };
            let configuration = application::thought_process_service::ComponentExecutionConfig {
                adapter,
                authorization: application::thought_process_service::ComponentExecutionAuthorization::Experiment {
                    paid_call_budget: application::thought_process_service::PaidCallBudget {
                        unit: application::thought_process_service::PaidCallBudgetUnit::LlmAdapterCall,
                        limit: paid_call_budget,
                        consumed: 0,
                    },
                },
            };
            let execution = application::thought_process_service::execute_saved_decision_component(
                input,
                configuration,
            )
            .await;
            println!(
                "{}",
                serde_json::to_string_pretty(&execution)
                    .map_err(|err| format!("decision execution serialization failed: {}", err))?
            );
            match execution.state {
                application::thought_process_service::ComponentExecutionState::Completed => Ok(()),
                _ => Err(execution
                    .error
                    .map(|failure| failure.message())
                    .unwrap_or_else(|| "decision execution did not complete".to_string())),
            }
        }
    }
}
