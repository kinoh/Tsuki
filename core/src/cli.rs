use std::path::PathBuf;

#[derive(Debug, Clone)]
pub(crate) enum CliCommand {
    Serve,
    Backfill {
        limit: Option<usize>,
    },
    BackfillConversationRecall {
        limit: Option<usize>,
    },
    InspectDecision {
        input_path: PathBuf,
    },
    RunDecision {
        input_path: PathBuf,
        adapter: DecisionAdapterCli,
        paid_call_budget: u32,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum DecisionAdapterCli {
    Fixture {
        fixture_path: PathBuf,
    },
    ResponseApi {
        model: String,
        instructions: String,
        temperature: Option<f32>,
        max_output_tokens: Option<u32>,
    },
}

pub(crate) fn parse_cli_command() -> Result<CliCommand, String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() {
        return Ok(CliCommand::Serve);
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_usage();
        std::process::exit(0);
    }

    parse_cli_args(args)
}

fn parse_cli_args(args: Vec<String>) -> Result<CliCommand, String> {
    match args[0].as_str() {
        "serve" => Ok(CliCommand::Serve),
        "backfill" => {
            let mut limit = None;
            let mut idx = 1usize;
            while idx < args.len() {
                match args[idx].as_str() {
                    "--limit" => {
                        let value = args.get(idx + 1).ok_or("--limit requires a value")?;
                        limit = Some(
                            value
                                .parse::<usize>()
                                .map_err(|err| format!("invalid --limit: {}", err))?
                                .max(1),
                        );
                        idx += 2;
                    }
                    option => return Err(format!("unknown option for backfill: {}", option)),
                }
            }
            Ok(CliCommand::Backfill { limit })
        }
        "backfill-conversation-recall" => {
            let mut limit = None;
            let mut idx = 1usize;
            while idx < args.len() {
                match args[idx].as_str() {
                    "--limit" => {
                        let value = args.get(idx + 1).ok_or("--limit requires a value")?;
                        limit = Some(
                            value
                                .parse::<usize>()
                                .map_err(|err| format!("invalid --limit: {}", err))?
                                .max(1),
                        );
                        idx += 2;
                    }
                    option => {
                        return Err(format!(
                            "unknown option for backfill-conversation-recall: {}",
                            option
                        ))
                    }
                }
            }
            Ok(CliCommand::BackfillConversationRecall { limit })
        }
        "component" => parse_component_command(&args[1..]),
        command => Err(format!("unknown command: {}", command)),
    }
}

fn parse_component_command(args: &[String]) -> Result<CliCommand, String> {
    let subcommand = args
        .first()
        .ok_or("component requires inspect-decision or run-decision")?;
    match subcommand.as_str() {
        "inspect-decision" => {
            let input_path = parse_required_path_option(&args[1..], "--input", "inspect-decision")?;
            if args.len() != 3 {
                return Err("inspect-decision accepts only --input PATH".to_string());
            }
            Ok(CliCommand::InspectDecision { input_path })
        }
        "run-decision" => parse_run_decision_command(&args[1..]),
        command => Err(format!("unknown component command: {}", command)),
    }
}

fn parse_run_decision_command(args: &[String]) -> Result<CliCommand, String> {
    let mut input_path = None;
    let mut adapter = None::<String>;
    let mut fixture_path = None;
    let mut model = None;
    let mut instructions = None;
    let mut temperature = None;
    let mut max_output_tokens = None;
    let mut paid_call_budget = None;
    let mut idx = 0usize;
    while idx < args.len() {
        let option = &args[idx];
        let value = args
            .get(idx + 1)
            .ok_or_else(|| format!("{} requires a value", option))?;
        match option.as_str() {
            "--input" => input_path = Some(PathBuf::from(value)),
            "--adapter" => adapter = Some(value.clone()),
            "--fixture" => fixture_path = Some(PathBuf::from(value)),
            "--model" => model = Some(value.clone()),
            "--instructions" => instructions = Some(value.clone()),
            "--temperature" => {
                temperature = Some(
                    value
                        .parse::<f32>()
                        .map_err(|err| format!("invalid --temperature: {}", err))?,
                )
            }
            "--max-output-tokens" => {
                max_output_tokens = Some(
                    value
                        .parse::<u32>()
                        .map_err(|err| format!("invalid --max-output-tokens: {}", err))?,
                )
            }
            "--paid-call-budget" => {
                paid_call_budget = Some(
                    value
                        .parse::<u32>()
                        .map_err(|err| format!("invalid --paid-call-budget: {}", err))?,
                )
            }
            _ => return Err(format!("unknown option for run-decision: {}", option)),
        }
        idx += 2;
    }
    let input_path = input_path.ok_or("run-decision requires --input PATH")?;
    let paid_call_budget = paid_call_budget.ok_or("run-decision requires --paid-call-budget N")?;
    let adapter = match adapter.as_deref() {
        Some("fixture") => {
            if model.is_some()
                || instructions.is_some()
                || temperature.is_some()
                || max_output_tokens.is_some()
            {
                return Err(
                    "fixture adapter accepts only --fixture with the shared options".to_string(),
                );
            }
            DecisionAdapterCli::Fixture {
                fixture_path: fixture_path.ok_or("fixture adapter requires --fixture PATH")?,
            }
        }
        Some("response-api") => {
            if fixture_path.is_some() {
                return Err("response-api adapter does not accept --fixture".to_string());
            }
            DecisionAdapterCli::ResponseApi {
                model: model.ok_or("response-api adapter requires --model NAME")?,
                instructions: instructions
                    .ok_or("response-api adapter requires --instructions TEXT")?,
                temperature,
                max_output_tokens,
            }
        }
        Some(other) => return Err(format!("unknown decision adapter: {}", other)),
        None => return Err("run-decision requires --adapter fixture|response-api".to_string()),
    };
    Ok(CliCommand::RunDecision {
        input_path,
        adapter,
        paid_call_budget,
    })
}

fn parse_required_path_option(
    args: &[String],
    option: &str,
    command: &str,
) -> Result<PathBuf, String> {
    if args.len() != 2 || args[0] != option {
        return Err(format!("{} requires {} PATH", command, option));
    }
    Ok(PathBuf::from(&args[1]))
}

fn print_usage() {
    println!("tsuki-core-rust");
    println!("Usage:");
    println!("  tsuki-core-rust [serve]");
    println!("  tsuki-core-rust backfill [--limit N]");
    println!("  tsuki-core-rust backfill-conversation-recall [--limit N]");
    println!("  tsuki-core-rust component inspect-decision --input PATH");
    println!("  tsuki-core-rust component run-decision --input PATH --adapter fixture --fixture PATH --paid-call-budget N");
    println!("  tsuki-core-rust component run-decision --input PATH --adapter response-api --model NAME --instructions TEXT [--temperature N] [--max-output-tokens N] --paid-call-budget N");
}

#[cfg(test)]
mod tests {
    use super::{parse_cli_args, CliCommand, DecisionAdapterCli};
    use std::path::PathBuf;

    #[test]
    fn component_inspection_requires_only_input_path() {
        let command = parse_cli_args(vec![
            "component".to_string(),
            "inspect-decision".to_string(),
            "--input".to_string(),
            "saved.json".to_string(),
        ])
        .expect("must parse");

        assert!(matches!(
            command,
            CliCommand::InspectDecision { input_path } if input_path == PathBuf::from("saved.json")
        ));
    }

    #[test]
    fn component_run_requires_explicit_adapter_and_budget() {
        let error = parse_cli_args(vec![
            "component".to_string(),
            "run-decision".to_string(),
            "--input".to_string(),
            "saved.json".to_string(),
            "--adapter".to_string(),
            "fixture".to_string(),
            "--fixture".to_string(),
            "fixture.json".to_string(),
        ])
        .expect_err("budget must be explicit");

        assert_eq!(error, "run-decision requires --paid-call-budget N");
    }

    #[test]
    fn component_run_parses_explicit_fixture_adapter() {
        let command = parse_cli_args(vec![
            "component".to_string(),
            "run-decision".to_string(),
            "--input".to_string(),
            "saved.json".to_string(),
            "--adapter".to_string(),
            "fixture".to_string(),
            "--fixture".to_string(),
            "fixture.json".to_string(),
            "--paid-call-budget".to_string(),
            "0".to_string(),
        ])
        .expect("must parse");

        assert!(matches!(
            command,
            CliCommand::RunDecision {
                input_path,
                adapter: DecisionAdapterCli::Fixture { fixture_path },
                paid_call_budget: 0,
            } if input_path == PathBuf::from("saved.json") && fixture_path == PathBuf::from("fixture.json")
        ));
    }
}
