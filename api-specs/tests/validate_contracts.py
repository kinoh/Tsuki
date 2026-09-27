#!/usr/bin/env python3
"""Validate the checked-in API contracts and isolated component examples offline.

This intentionally uses only the repository contract and fixture files. It does not start Tsuki,
contact a provider, or require runtime state.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import Any

try:
    import jsonschema
    import yaml
except ImportError as error:  # pragma: no cover - exercised by the command environment
    raise SystemExit(
        "contract validation requires installed Python packages PyYAML and jsonschema: "
        f"{error}"
    ) from error


ROOT = Path(__file__).resolve().parents[2]
OPENAPI_PATH = ROOT / "api-specs" / "openapi.yaml"
ASYNCAPI_PATH = ROOT / "api-specs" / "asyncapi.yaml"
FIXTURE_DIR = ROOT / "core" / "tests" / "fixtures" / "component-experiments"


class UniqueKeyLoader(yaml.SafeLoader):
    """SafeLoader variant that rejects duplicate YAML mapping keys."""


def construct_unique_mapping(loader: UniqueKeyLoader, node: yaml.MappingNode, deep: bool = False) -> dict:
    mapping: dict[Any, Any] = {}
    for key_node, value_node in node.value:
        key = loader.construct_object(key_node, deep=deep)
        if key in mapping:
            raise ValueError(f"duplicate YAML key: {key!r}")
        mapping[key] = loader.construct_object(value_node, deep=deep)
    return mapping


UniqueKeyLoader.add_constructor(
    yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG,
    construct_unique_mapping,
)


def load_yaml(path: Path) -> dict[str, Any]:
    with path.open(encoding="utf-8") as stream:
        document = yaml.load(stream, Loader=UniqueKeyLoader)
    if not isinstance(document, dict):
        raise ValueError(f"{path} must contain a mapping")
    return document


def load_json(path: Path) -> Any:
    with path.open(encoding="utf-8") as stream:
        return json.load(stream)


def local_pointer(document: dict[str, Any], reference: str) -> Any:
    if not reference.startswith("#/"):
        raise ValueError(f"external or malformed reference is not supported: {reference}")
    value: Any = document
    for segment in reference[2:].split("/"):
        segment = segment.replace("~1", "/").replace("~0", "~")
        try:
            value = value[segment]
        except (KeyError, IndexError, TypeError) as error:
            raise ValueError(f"unresolved local reference: {reference}") from error
    return value


def walk(value: Any):
    yield value
    if isinstance(value, dict):
        for child in value.values():
            yield from walk(child)
    elif isinstance(value, list):
        for child in value:
            yield from walk(child)


def normalize_nullable(value: Any) -> Any:
    """Translate OpenAPI 3 nullable into JSON Schema Draft 4 anyOf."""

    if isinstance(value, list):
        return [normalize_nullable(item) for item in value]
    if not isinstance(value, dict):
        return value
    nullable = value.get("nullable") is True
    normalized = {
        key: normalize_nullable(child)
        for key, child in value.items()
        if key != "nullable"
    }
    if nullable:
        return {"anyOf": [normalized, {"type": "null"}]}
    return normalized


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def validate_schema(
    document: dict[str, Any],
    schema_name: str,
    instance: Any,
    instance_name: str,
) -> None:
    normalized = normalize_nullable(document)
    resolver = jsonschema.RefResolver.from_schema(normalized)
    validator = jsonschema.Draft4Validator(
        {"$ref": f"#/components/schemas/{schema_name}"},
        resolver=resolver,
    )
    errors = sorted(validator.iter_errors(instance), key=lambda error: list(error.path))
    if errors:
        details = "; ".join(
            f"{instance_name} at {list(error.path) or '<root>'}: {error.message}"
            for error in errors
        )
        raise ValueError(details)


def validate_fixture_response(fixture: Any, fixture_name: str) -> None:
    require(isinstance(fixture, dict), f"{fixture_name} must be an object")
    require(set(fixture) == {"text", "usage"}, f"{fixture_name} must contain exactly text and usage")
    require(isinstance(fixture.get("text"), str), f"{fixture_name}.text must be a string")
    if fixture["usage"] is None:
        return
    usage = fixture["usage"]
    usage_fields = {
        "input_tokens",
        "output_tokens",
        "total_tokens",
        "reasoning_tokens",
        "cached_input_tokens",
    }
    require(isinstance(usage, dict), f"{fixture_name}.usage must be an object or null")
    require(set(usage) == usage_fields, f"{fixture_name}.usage must expose every usage field")
    for field, value in usage.items():
        require(
            value is None or (isinstance(value, int) and not isinstance(value, bool) and value >= 0),
            f"{fixture_name}.usage.{field} must be a non-negative integer or null",
        )


def validate_contract(document: dict[str, Any]) -> tuple[int, int, int]:
    paths = document.get("paths")
    schemas = document.get("components", {}).get("schemas")
    require(isinstance(paths, dict), "OpenAPI paths must be a mapping")
    require(isinstance(schemas, dict), "OpenAPI component schemas must be a mapping")

    operation_ids: set[str] = set()
    for path, path_item in paths.items():
        require(isinstance(path_item, dict), f"path item must be a mapping: {path}")
        path_parameters = {
            parameter.get("name")
            for parameter in path_item.get("parameters", [])
            if isinstance(parameter, dict) and parameter.get("in") == "path"
        }
        for method, operation in path_item.items():
            if method in {"parameters", "summary", "description", "servers"}:
                continue
            require(isinstance(operation, dict), f"operation must be a mapping: {method} {path}")
            operation_id = operation.get("operationId")
            require(isinstance(operation_id, str) and operation_id, f"missing operationId: {method} {path}")
            require(operation_id not in operation_ids, f"duplicate operationId: {operation_id}")
            operation_ids.add(operation_id)
            declared_parameters = set(path_parameters)
            declared_parameters.update(
                parameter.get("name")
                for parameter in operation.get("parameters", [])
                if isinstance(parameter, dict) and parameter.get("in") == "path"
            )
            for parameter_name in __import__("re").findall(r"\{([^}]+)\}", path):
                require(
                    parameter_name in declared_parameters,
                    f"path parameter {parameter_name!r} is not declared: {method} {path}",
                )

    for value in walk(document):
        if isinstance(value, dict) and "$ref" in value:
            local_pointer(document, value["$ref"])

    removed_paths = {
        "/admin/thought-process/run",
        "/admin/thought-process/dry-run-events/commit",
        "/admin/thought-process/components/{component}/run",
        "/admin/executions/{execution_id}/completion-unknown",
    }
    require(removed_paths.isdisjoint(paths), "removed legacy thought-process paths remain in OpenAPI")
    removed_schemas = {
        "ThoughtProcessRunMode",
        "ThoughtProcessRunRequest",
        "ThoughtProcessRunResponse",
        "ThoughtProcessCommitDryRunRequest",
        "ThoughtProcessCommitDryRunResponse",
        "ThoughtProcessInspection",
        "ThoughtProcessComponentRunRequest",
        "ThoughtProcessComponentRunResponse",
        "CompletionUnknownResolutionRequest",
        "IntentCandidate",
        "IntentScore",
        "DecisionAction",
        "UserReplySelection",
        "DeliberationContributions",
        "ComponentTrace",
    }
    require(removed_schemas.isdisjoint(schemas), "removed legacy thought-process schemas remain")

    execution_record = schemas["ExecutionRecord"]
    forbidden_execution_fields = {
        "eligible_at_ms",
        "claim_owner",
        "claim_token",
        "lease_expires_at_ms",
        "attempt_count",
        "recovery_safety",
        "completion_unknown_reason",
        "operator_disposition",
        "operator_disposition_reason",
    }
    require(
        forbidden_execution_fields.isdisjoint(execution_record.get("properties", {})),
        "execution record still exposes queue-control fields",
    )
    require(
        forbidden_execution_fields.isdisjoint(execution_record.get("required", [])),
        "execution record still requires queue-control fields",
    )

    event_history = paths["/admin/thought-process/event-history"]["post"]
    require(event_history.get("security") == [{"AdminSessionAuth": []}], "event-history must use admin session auth")
    event_request_ref = event_history["requestBody"]["content"]["application/json"]["schema"]["$ref"]
    require(
        event_request_ref == "#/components/schemas/ThoughtProcessEventHistoryRequest",
        "event-history must use ThoughtProcessEventHistoryRequest",
    )
    event_request = schemas["ThoughtProcessEventHistoryRequest"]
    require(event_request.get("additionalProperties") is False, "event-history request must reject unknown fields")
    require(
        set(event_request.get("properties", {}))
        == {"input", "history_limit", "history_cutoff_ts", "exclude_event_ids"},
        "event-history request properties do not match the strict Rust DTO",
    )

    required_paths = {
        "/admin/thought-process/event-history",
        "/admin/thought-process/experiments/decision",
        "/admin/thought-process/experiments/contributor",
        "/admin/thought-process/experiments/cognition",
        "/admin/thought-process/experiments/action-execution",
        "/admin/thought-process/experiments/template",
        "/admin/thought-process/experiments/full",
        "/admin/executions",
        "/admin/projections/conversation-recall/repairs",
        "/admin/projections/{projection_name}/events/{event_id}",
        "/admin/projections/{projection_name}/events/{event_id}/retry",
    }
    require(required_paths <= set(paths), "one or more implemented admin paths are missing")

    for path, method in (("template", "get"), ("full", "post")):
        operation = paths[f"/admin/thought-process/experiments/{path}"][method]
        require(operation.get("security") == [{"AdminSessionAuth": []}], f"{path} must use admin session auth")
    require(
        set(schemas["FullExperimentConfig"]["required"])
        == {"contributors", "decision", "action_execution"},
        "whole experiments must declare their adapters without call-limit configuration",
    )

    execution_statuses = schemas["ExecutionStatus"].get("enum")
    require(
        execution_statuses == ["started", "completed", "completed_no_action", "failed", "budget_stopped"],
        "execution observation statuses are incomplete or reordered",
    )
    component_statuses = schemas["ExecutionComponentCall"]["properties"]["status"].get("enum")
    require(
        component_statuses == ["started", "completed", "failed", "budget_stopped"],
        "component observation statuses are incomplete or reordered",
    )
    component_forbidden_fields = {
        "claim_token",
        "claim_owner",
        "lease_expires_at_ms",
        "attempt_count",
        "recovery_safety",
        "completion_unknown_reason",
        "operator_disposition",
        "operator_disposition_reason",
    }
    require(
        component_forbidden_fields.isdisjoint(schemas["ExecutionComponentCall"].get("properties", {})),
        "component call still exposes queue-control fields",
    )
    require(
        set(schemas["FixtureExperimentAdapterConfig"].get("required", [])) == {"kind", "response"},
        "fixture adapter must embed its response payload",
    )
    require(
        "fixture_path" not in schemas["FixtureExperimentAdapterConfig"].get("properties", {}),
        "fixture adapter must not expose a server-local path",
    )
    require(
        set(schemas["DecisionOutput"].get("required", [])) == {"actions", "reason"},
        "Decision output must contain typed actions and reason",
    )
    require(
        schemas["DecisionOutput"]["properties"]["actions"]["items"]["$ref"]
        == "#/components/schemas/Action",
        "Decision output actions must use the typed Action contract",
    )
    require(
        set(schemas["DecisionContext"].get("required", []))
        == {"context", "available_actions", "action_context"},
        "Decision context must remain limited to cognition-owned context and actions",
    )
    require(
        set(schemas["DeliberationOutput"].get("required", [])) == {"contributions"},
        "deliberation output must contain source/text contributions",
    )
    require(
        set(schemas["FocusPragmaticIntent"].get("required", []))
        == {"operation", "motive", "target", "aim"},
        "user-reply actions must carry a complete focus-pragmatic intent",
    )
    require(
        set(schemas["CognitionComponentInput"].get("required", []))
        == {"origin", "event_history", "snapshot"},
        "cognition input must include event history and captured snapshot",
    )
    require(
        "deliberation_contributors" not in schemas["CognitionSnapshot"]["properties"],
        "active contributors are orchestration configuration, not cognition input",
    )
    require(
        set(schemas["ActionComponentInput"].get("required", []))
        == {"origin", "available_actions", "selected_actions", "action_context", "fixture_effects"},
        "action input must include typed selection and effect fixtures",
    )
    for envelope_name in (
        "CognitionExperimentEnvelope",
        "ActionExecutionExperimentEnvelope",
    ):
        properties = schemas[envelope_name].get("properties", {})
        require("configuration" not in properties, f"{envelope_name} must not require LLM configuration")
        require("rendered_prompt" not in properties, f"{envelope_name} must not require a prompt")
        require(
            set(schemas[envelope_name].get("required", []))
            >= {
                "component",
                "input",
                "state",
                "duration_ms",
                "adapter_invocations",
                "calls",
                "output",
                "error",
                "memory_observations",
                "memory_changes",
            },
            f"{envelope_name} lost observation fields",
        )
    for request_name in ("CognitionExperimentRunRequest", "ActionExecutionExperimentRunRequest"):
        require(
            set(schemas[request_name].get("properties", {})) == {"input"},
            f"{request_name} must remain input-only",
        )
    require(
        set(schemas["AdapterInvocationAccounting"]["properties"]) == {"consumed"},
        "adapter accounting must retain observed counts without imposing limits",
    )
    for name in ("ComponentExperimentConfig", "ResponseApiExperimentAdapterConfig", "FullExperimentConfig"):
        require(
            not {"adapter_invocation_limit", "paid_provider_request_limit"} & set(schemas[name]["properties"]),
            f"{name} must not impose call-limit configuration",
        )
    usage_schema = schemas["ExperimentLlmUsage"]
    require(
        set(usage_schema.get("required", []))
        == {"input_tokens", "output_tokens", "total_tokens", "reasoning_tokens", "cached_input_tokens"},
        "experiment usage must expose every nullable token field",
    )
    for field in usage_schema["required"]:
        require(usage_schema["properties"][field].get("nullable") is True, f"usage field is not nullable: {field}")
    call_usage = schemas["ExecutionCallUsage"]
    require({"elapsed_ms", "error"} <= set(call_usage.get("required", [])), "execution call usage lost required nullable fields")
    require(call_usage["properties"]["elapsed_ms"].get("nullable") is True, "elapsed_ms must be nullable")
    require(call_usage["properties"]["error"].get("nullable") is True, "call error must be nullable")
    require(call_usage["properties"]["error"].get("minLength") == 1, "present call errors must be non-empty")
    require(
        schemas["ProjectionRetryResponse"]["properties"]["outcome"].get("enum")
        == ["projected", "failed", "state_update_failed"],
        "projection retry outcomes are incomplete",
    )
    require(
        set(schemas["ProjectionRetryResponse"].get("required", []))
        == {"outcome", "state", "provider_error", "state_error"},
        "projection retry response does not preserve distinct failure fields",
    )

    return len(paths), len(schemas), len(operation_ids)


def validate_asyncapi(document: dict[str, Any]) -> None:
    require(document.get("asyncapi") == "3.0.0", "AsyncAPI must use version 3.0.0")
    channels = document.get("channels")
    require(isinstance(channels, dict) and "/ws" in channels, "AsyncAPI must define /ws")
    ws = channels["/ws"]
    require(isinstance(ws, dict), "AsyncAPI /ws channel must be a mapping")
    require("subscribe" in ws and "publish" in ws, "AsyncAPI /ws must define both directions")
    require(
        "replay" in ws.get("description", "") and "observation" in ws.get("description", ""),
        "AsyncAPI /ws must document observation-only reconnect behavior",
    )
    for value in walk(document):
        if isinstance(value, dict) and "$ref" in value:
            local_pointer(document, value["$ref"])


def validate_fixtures(document: dict[str, Any]) -> int:
    fixture_names = {
        "decision-input.json": "DecisionComponentInput",
        "decision-response.json": None,
        "contributor-input.json": "ContributorComponentInput",
        "contributor-response.json": None,
        "cognition-input.json": "CognitionComponentInput",
        "cognition-output.json": "CognitionComponentOutput",
        "action-execution-input.json": "ActionComponentInput",
        "action-execution-output.json": "ActionComponentOutput",
    }
    for filename, schema_name in fixture_names.items():
        path = FIXTURE_DIR / filename
        require(path.is_file(), f"missing checked-in fixture: {path}")
        fixture = load_json(path)
        if schema_name:
            validate_schema(document, schema_name, fixture, filename)
            if filename.endswith("-input.json"):
                require(fixture["origin"]["kind"] == "synthetic", f"{filename} must be explicitly synthetic")
                require(fixture["origin"]["description"].strip(), f"{filename} synthetic description is empty")
        else:
            validate_fixture_response(fixture, filename)

    actual_files = {path.name for path in FIXTURE_DIR.glob("*.json")}
    require(actual_files == set(fixture_names), "fixture directory contains an unvalidated JSON fixture")

    decision_fixture = load_json(FIXTURE_DIR / "decision-response.json")
    decision_output = json.loads(decision_fixture["text"])
    validate_schema(document, "DecisionOutput", decision_output, "decision-response.json text")
    require(
        decision_output == {"actions": [], "reason": "The fixture intentionally selects no action."},
        "Decision fixture must be a typed no-action output",
    )
    contributor_fixture = load_json(FIXTURE_DIR / "contributor-response.json")
    require(contributor_fixture["text"].strip(), "Contributor fixture must contain a source/text contribution")
    action_input = load_json(FIXTURE_DIR / "action-execution-input.json")
    selected_actions = action_input["selected_actions"]
    fixture_effects = action_input["fixture_effects"]
    require(
        len({effect["action_index"] for effect in fixture_effects}) == len(fixture_effects),
        "action fixture action_index values must be unique",
    )
    require(
        len(fixture_effects) == len(selected_actions),
        "action fixture must provide one effect per selected action",
    )
    for index, action in enumerate(selected_actions):
        effect = next(
            (candidate for candidate in fixture_effects if candidate["action_index"] == index),
            None,
        )
        require(effect is not None, f"action fixture is missing action_index={index}")
        require(
            effect["action_name"] == action["name"],
            f"action fixture name mismatch at action_index={index}",
        )
        require(
            (effect["output"] is None) != (effect["error"] is None),
            f"action fixture must specify exactly one output or error at action_index={index}",
        )

    fixture_configuration = {
        "adapter": {"kind": "fixture", "response": decision_fixture},
    }
    full_request = {
        "input": load_json(FIXTURE_DIR / "cognition-input.json"),
        "configuration": {
            "contributors": [],
            "decision": fixture_configuration,
            "action_execution": fixture_configuration,
        },
    }
    validate_schema(document, "FullExperimentRunRequest", full_request, "fixture whole experiment")
    draft = json.loads(json.dumps(full_request))
    for component in ("decision", "action_execution"):
        draft["configuration"][component]["adapter"] = {
            "kind": "response_api",
            "model": "example-model",
            "instructions": "Example test instructions.",
        }
    validate_schema(document, "FullExperimentTemplate", draft, "editable live template")
    validate_schema(document, "FullExperimentRunRequest", draft, "live request without call limits")
    for target, field, value in (
        (draft["configuration"], "paid_provider_request_limit", 5),
        (draft["configuration"]["decision"], "adapter_invocation_limit", {"limit": 1}),
        (draft["configuration"]["decision"]["adapter"], "paid_provider_request_limit", 5),
    ):
        target[field] = value
        try:
            validate_schema(document, "FullExperimentRunRequest", draft, "removed call-limit field")
        except ValueError:
            pass
        else:
            raise ValueError(f"removed call-limit field was accepted: {field}")
        finally:
            del target[field]
    return len(fixture_names)


def main() -> int:
    document = load_yaml(OPENAPI_PATH)
    asyncapi = load_yaml(ASYNCAPI_PATH)
    validate_asyncapi(asyncapi)
    path_count, schema_count, operation_count = validate_contract(document)
    fixture_count = validate_fixtures(document)
    print(
        "contract_ok "
        f"paths={path_count} schemas={schema_count} operations={operation_count} "
        f"fixtures={fixture_count} refs=resolved"
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError, json.JSONDecodeError, yaml.YAMLError) as error:
        print(f"contract_invalid: {error}", file=sys.stderr)
        raise SystemExit(1) from error
