use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use crate::app_state::AppState;
use crate::application::execution_service::{
    claim_next_runtime_execution, process_claimed_runtime_execution, runtime_execution_runner,
    wait_for_runtime_execution_work, ExecutionClock, RuntimeExecutionClaimRequest,
    RuntimeExecutionRunner, SystemExecutionClock, RUNTIME_EXECUTION_KIND,
};
use crate::execution_store::{
    ExecutionClaim, ExecutionRecord, ExecutionStatus, ExecutionStore, StaleRecoveryResult,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RuntimeClaimLeasePolicy {
    duration_ms: i64,
}

impl RuntimeClaimLeasePolicy {
    fn new(duration_ms: u64) -> Result<Self, String> {
        if duration_ms == 0 {
            return Err("execution.claim_lease_ms must be greater than zero".to_string());
        }
        let duration_ms = i64::try_from(duration_ms)
            .map_err(|_| "execution.claim_lease_ms exceeds signed 64-bit range".to_string())?;
        Ok(Self { duration_ms })
    }

    fn expires_at(self, claimed_at_ms: i64) -> Result<i64, String> {
        claimed_at_ms.checked_add(self.duration_ms).ok_or_else(|| {
            format!(
                "execution claim lease deadline overflow: claimed_at_ms={claimed_at_ms} duration_ms={}",
                self.duration_ms
            )
        })
    }
}

pub(crate) async fn recover_and_start_runtime_execution_worker(
    state: AppState,
    claim_lease_ms: u64,
) -> Result<(), String> {
    let lease_policy = RuntimeClaimLeasePolicy::new(claim_lease_ms)?;
    let clock: Arc<dyn ExecutionClock> = Arc::new(SystemExecutionClock);
    let store = ExecutionStore::new(state.services.db.clone());
    recover_and_log_store(&store, clock.now_ms()?).await?;
    let runner = runtime_execution_runner(state, clock.clone());

    let worker_id = format!("runtime-worker-{}", Uuid::new_v4());
    tokio::spawn(async move {
        if let Err(error) =
            run_runtime_execution_worker(store, runner, worker_id.clone(), lease_policy, clock)
                .await
        {
            eprintln!(
                "RUNTIME_EXECUTION_WORKER_STOPPED worker_id={} error={}",
                worker_id, error
            );
        }
    });
    Ok(())
}

async fn run_runtime_execution_worker(
    store: ExecutionStore,
    runner: Arc<dyn RuntimeExecutionRunner>,
    worker_id: String,
    lease_policy: RuntimeClaimLeasePolicy,
    clock: Arc<dyn ExecutionClock>,
) -> Result<(), String> {
    let mut driver = RuntimeExecutionDriver::new(store, runner, worker_id, lease_policy, clock);
    loop {
        if driver.in_flight.is_none() {
            if driver.try_start_next().await? == RuntimeDriverStart::Started {
                continue;
            }
        }

        let now_ms = driver.clock.now_ms()?;
        let next_deadline = driver.next_deadline().await?;
        if matches!(next_deadline, Some(deadline_ms) if deadline_ms <= now_ms) {
            driver.service_due_deadline().await?;
            continue;
        }

        if driver.in_flight.is_some() {
            let settlement = match next_deadline {
                Some(deadline_ms) => {
                    let delay_ms = u64::try_from(deadline_ms - now_ms).map_err(|_| {
                        format!(
                            "runtime execution lease delay is invalid: now_ms={now_ms} deadline_ms={deadline_ms}"
                        )
                    })?;
                    let task = &mut driver
                        .in_flight
                        .as_mut()
                        .expect("in-flight runtime task must exist")
                        .task;
                    tokio::select! {
                        result = task => Some(result),
                        _ = wait_for_runtime_execution_work() => None,
                        _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => None,
                    }
                }
                None => {
                    let task = &mut driver
                        .in_flight
                        .as_mut()
                        .expect("in-flight runtime task must exist")
                        .task;
                    tokio::select! {
                        result = task => Some(result),
                        _ = wait_for_runtime_execution_work() => None,
                    }
                }
            };
            match settlement {
                Some(result) => driver.handle_settlement(result).await?,
                None => {
                    driver.service_due_deadline().await?;
                }
            }
            continue;
        }

        match next_deadline {
            Some(deadline_ms) => {
                let delay_ms = u64::try_from(deadline_ms - now_ms).map_err(|_| {
                    format!(
                        "runtime execution lease delay is invalid: now_ms={now_ms} deadline_ms={deadline_ms}"
                    )
                })?;
                tokio::select! {
                    _ = wait_for_runtime_execution_work() => {}
                    _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {
                        driver.service_due_deadline().await?;
                    }
                }
            }
            None => wait_for_runtime_execution_work().await,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuntimeDriverStart {
    Started,
    NoEligibleWork,
    AlreadyInFlight,
}

struct InFlightRuntimeExecution {
    claim: ExecutionClaim,
    task: tokio::task::JoinHandle<Result<ExecutionRecord, String>>,
}

struct RuntimeExecutionDriver {
    store: ExecutionStore,
    runner: Arc<dyn RuntimeExecutionRunner>,
    worker_id: String,
    lease_policy: RuntimeClaimLeasePolicy,
    clock: Arc<dyn ExecutionClock>,
    in_flight: Option<InFlightRuntimeExecution>,
}

impl RuntimeExecutionDriver {
    fn new(
        store: ExecutionStore,
        runner: Arc<dyn RuntimeExecutionRunner>,
        worker_id: String,
        lease_policy: RuntimeClaimLeasePolicy,
        clock: Arc<dyn ExecutionClock>,
    ) -> Self {
        Self {
            store,
            runner,
            worker_id,
            lease_policy,
            clock,
            in_flight: None,
        }
    }

    async fn try_start_next(&mut self) -> Result<RuntimeDriverStart, String> {
        if self.in_flight.is_some() {
            return Ok(RuntimeDriverStart::AlreadyInFlight);
        }
        let claimed_at_ms = self.clock.now_ms()?;
        let request = RuntimeExecutionClaimRequest {
            worker_id: self.worker_id.clone(),
            claim_token: Uuid::new_v4().to_string(),
            claimed_at_ms,
            lease_expires_at_ms: self.lease_policy.expires_at(claimed_at_ms)?,
        };
        let Some(claim) = claim_next_runtime_execution(&self.store, request).await? else {
            return Ok(RuntimeDriverStart::NoEligibleWork);
        };
        let execution_id = claim.execution.execution_id.clone();
        let store = self.store.clone();
        let runner = self.runner.clone();
        let clock = self.clock.clone();
        let task_claim = claim.clone();
        let task = tokio::spawn(async move {
            process_claimed_runtime_execution(&store, runner.as_ref(), task_claim, clock.as_ref())
                .await
        });
        println!(
            "RUNTIME_EXECUTION_STARTED worker_id={} execution_id={} claim_token={}",
            self.worker_id, execution_id, claim.claim_token
        );
        self.in_flight = Some(InFlightRuntimeExecution { claim, task });
        Ok(RuntimeDriverStart::Started)
    }

    async fn next_deadline(&self) -> Result<Option<i64>, String> {
        self.store
            .earliest_running_lease_expiry(RUNTIME_EXECUTION_KIND)
            .await
            .map_err(|error| error.to_string())
    }

    async fn service_due_deadline(&self) -> Result<bool, String> {
        let now_ms = self.clock.now_ms()?;
        let Some(deadline_ms) = self.next_deadline().await? else {
            return Ok(false);
        };
        if deadline_ms > now_ms {
            return Ok(false);
        }
        recover_and_log_store(&self.store, now_ms).await?;
        Ok(true)
    }

    async fn settle_in_flight(&mut self) -> Result<(), String> {
        let result = {
            let task = &mut self
                .in_flight
                .as_mut()
                .ok_or("runtime execution driver has no in-flight task")?
                .task;
            task.await
        };
        self.handle_settlement(result).await
    }

    async fn handle_settlement(
        &mut self,
        result: Result<Result<ExecutionRecord, String>, tokio::task::JoinError>,
    ) -> Result<(), String> {
        let in_flight = self
            .in_flight
            .take()
            .ok_or("runtime execution driver settled without an in-flight task")?;
        match result {
            Ok(Ok(execution)) => {
                println!(
                    "RUNTIME_EXECUTION_FINISHED worker_id={} execution_id={} status={} attempt_count={}",
                    self.worker_id,
                    execution.execution_id,
                    execution.status.as_str(),
                    execution.attempt_count
                );
                Ok(())
            }
            Ok(Err(error)) if self.is_late_settlement_rejection(&in_flight.claim, &error).await? => {
                println!(
                    "RUNTIME_EXECUTION_LATE_SETTLEMENT_REJECTED worker_id={} execution_id={} claim_token={} error={}",
                    self.worker_id,
                    in_flight.claim.execution.execution_id,
                    in_flight.claim.claim_token,
                    error
                );
                Ok(())
            }
            Ok(Err(error)) => Err(format!(
                "runtime execution failed after start: execution_id={} claim_token={} error={error}",
                in_flight.claim.execution.execution_id, in_flight.claim.claim_token
            )),
            Err(error) => Err(format!(
                "runtime execution task crashed: execution_id={} claim_token={} error={error}",
                in_flight.claim.execution.execution_id, in_flight.claim.claim_token
            )),
        }
    }

    async fn is_late_settlement_rejection(
        &self,
        claim: &ExecutionClaim,
        error: &str,
    ) -> Result<bool, String> {
        if !error.contains("operation=finish_execution") {
            return Ok(false);
        }
        let execution = self
            .store
            .get_execution(&claim.execution.execution_id)
            .await
            .map_err(|store_error| {
                format!(
                    "late settlement lookup failed: execution_id={} error={store_error}",
                    claim.execution.execution_id
                )
            })?
            .ok_or_else(|| {
                format!(
                    "late settlement execution disappeared: execution_id={}",
                    claim.execution.execution_id
                )
            })?;
        Ok(execution.status == ExecutionStatus::CompletionUnknown)
    }
}

async fn recover_and_log_store(store: &ExecutionStore, now_ms: i64) -> Result<(), String> {
    let result = store
        .recover_stale_of_kind(RUNTIME_EXECUTION_KIND, now_ms)
        .await
        .map_err(|error| error.to_string())?;
    log_recovery_result(now_ms, &result);
    Ok(())
}

fn log_recovery_result(now_ms: i64, result: &StaleRecoveryResult) {
    println!(
        "RUNTIME_EXECUTION_RECOVERY now_ms={} requeued_count={} completion_unknown_count={} requeued_execution_ids={} completion_unknown_execution_ids={}",
        now_ms,
        result.requeued_execution_ids.len(),
        result.completion_unknown_execution_ids.len(),
        result.requeued_execution_ids.join(","),
        result.completion_unknown_execution_ids.join(",")
    );
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    use async_trait::async_trait;
    use serde_json::json;
    use tokio::sync::Notify;
    use uuid::Uuid;

    use super::*;
    use crate::application::execution_service::RuntimeExecutionFailure;
    use crate::application::thought_process_service::BasicThoughtProcessConfig;
    use crate::config::DbConfig;
    use crate::db::Db;
    use crate::event::rehydrate_event;
    use crate::execution_store::{
        EventReferenceKind, ExecutionMode, ExecutionTerminalOutcome, NewExecution,
        NewExecutionEventReference,
    };

    struct TestDatabase {
        store: ExecutionStore,
        directory: PathBuf,
    }

    impl TestDatabase {
        async fn new(test_name: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "tsuki-runtime-driver-{test_name}-{}",
                Uuid::new_v4()
            ));
            let db = Db::connect(&DbConfig {
                path: directory.join("core.db").to_string_lossy().into_owned(),
                remote_url: None,
            })
            .await
            .expect("open isolated runtime-driver database");
            Self {
                store: ExecutionStore::new(db),
                directory,
            }
        }
    }

    impl Drop for TestDatabase {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.directory) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    panic!(
                        "failed to remove runtime-driver test directory {}: {error}",
                        self.directory.display()
                    );
                }
            }
        }
    }

    struct ManualClock {
        now_ms: AtomicI64,
    }

    impl ManualClock {
        fn new(now_ms: i64) -> Self {
            Self {
                now_ms: AtomicI64::new(now_ms),
            }
        }

        fn set(&self, now_ms: i64) {
            self.now_ms.store(now_ms, Ordering::SeqCst);
        }
    }

    impl ExecutionClock for ManualClock {
        fn now_ms(&self) -> Result<i64, String> {
            Ok(self.now_ms.load(Ordering::SeqCst))
        }
    }

    struct SlowPaidEffectRunner {
        starts: AtomicUsize,
        entered_paid_effect: Notify,
        release_paid_effect: Notify,
    }

    #[async_trait]
    impl RuntimeExecutionRunner for SlowPaidEffectRunner {
        async fn prepare(
            &self,
            _execution: &ExecutionRecord,
        ) -> Result<
            crate::application::execution_service::PreparedRuntimeExecution,
            RuntimeExecutionFailure,
        > {
            Ok(
                crate::application::execution_service::PreparedRuntimeExecution {
                    consumed_events: Vec::new(),
                    config: test_runtime_config(),
                },
            )
        }

        async fn execute(
            &self,
            _claim: &ExecutionClaim,
            _prepared: &crate::application::execution_service::PreparedRuntimeExecution,
        ) -> Result<
            crate::application::execution_service::RuntimeExecutionReport,
            RuntimeExecutionFailure,
        > {
            let ordinal = self.starts.fetch_add(1, Ordering::SeqCst);
            if ordinal == 0 {
                self.entered_paid_effect.notify_one();
                self.release_paid_effect.notified().await;
            }
            Ok(
                crate::application::execution_service::RuntimeExecutionReport {
                    terminal: ExecutionTerminalOutcome::CompletedNoAction {
                        output: Some(json!({"actions": []})),
                    },
                    components: Vec::new(),
                    produced_events: Vec::new(),
                },
            )
        }
    }

    fn test_runtime_config() -> crate::application::execution_service::RuntimeExecutionConfig {
        crate::application::execution_service::RuntimeExecutionConfig {
            history_limit: 1,
            thought_process: BasicThoughtProcessConfig {
                model: "fixture".to_string(),
                temperature: None,
                max_output_tokens: None,
                max_tool_rounds: 0,
                base_instructions: "fixture".to_string(),
                decision_instructions: "fixture".to_string(),
                action_execution_instructions: "fixture".to_string(),
                decision_action_planning_instructions: "fixture".to_string(),
                deliberation_contributor_instructions: "fixture".to_string(),
                deliberation_contributor_context_template: "{{context}}".to_string(),
                perform_task_instructions: "fixture".to_string(),
                active_deliberation_modules: Vec::new(),
            },
            router: crate::application::execution_service::RuntimeRouterConfigSnapshot {
                query_terms_max: 1,
                active_state_limit: 1,
                multimodal_embedding_enabled: false,
                multimodal_embedding_shadow_enabled: false,
                multimodal_embedding_primary_source: "text".to_string(),
                multimodal_embedding_model: "fixture".to_string(),
                multimodal_embedding_output_dimensionality: 0,
                symbolizer_model: None,
                router_model: "fixture".to_string(),
            },
            conversation_recall:
                crate::application::execution_service::RuntimeConversationRecallConfigSnapshot {
                    enabled: false,
                    top_k_hits: 0,
                    surrounding_event_window: 0,
                    semantic_weight: 0.0,
                    recency_weight: 0.0,
                    recency_tau_ms: 1.0,
                },
            runtime_tools: json!([]),
        }
    }

    async fn enqueue_runtime_execution(
        store: &ExecutionStore,
        execution_id: &str,
        created_at_ms: i64,
    ) {
        let event_id = format!("{execution_id}-event");
        let event = rehydrate_event(
            event_id.clone(),
            "2026-09-12T00:00:00Z".to_string(),
            "user".to_string(),
            "text".to_string(),
            json!({"text": execution_id}),
            vec!["input".to_string(), "type:message".to_string()],
        );
        store
            .persist_event_with_execution(
                &event,
                NewExecution {
                    execution_id: execution_id.to_string(),
                    execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
                    mode: ExecutionMode::Runtime,
                    input: json!({"fixture": execution_id}),
                    config: json!({"fixture": true}),
                    eligible_at_ms: created_at_ms,
                    created_at_ms,
                },
                NewExecutionEventReference {
                    reference_id: format!("{execution_id}-source"),
                    execution_id: execution_id.to_string(),
                    component_call_id: None,
                    event_id,
                    kind: EventReferenceKind::Source,
                    position: 0,
                    created_at_ms,
                },
            )
            .await
            .expect("persist driver fixture execution");
    }

    #[test]
    fn claim_lease_is_required_and_has_no_implicit_default() {
        assert!(RuntimeClaimLeasePolicy::new(0).is_err());
        assert_eq!(
            RuntimeClaimLeasePolicy::new(60_000)
                .unwrap()
                .expires_at(1_000)
                .unwrap(),
            61_000
        );
    }

    #[tokio::test]
    async fn driver_marks_expired_paid_effect_unknown_without_cancelling_or_restarting_it() {
        let test_db = TestDatabase::new("late-paid-effect").await;
        enqueue_runtime_execution(&test_db.store, "first", 1).await;
        enqueue_runtime_execution(&test_db.store, "second", 2).await;
        let clock = Arc::new(ManualClock::new(10));
        let runner = Arc::new(SlowPaidEffectRunner {
            starts: AtomicUsize::new(0),
            entered_paid_effect: Notify::new(),
            release_paid_effect: Notify::new(),
        });
        let mut driver = RuntimeExecutionDriver::new(
            test_db.store.clone(),
            runner.clone(),
            "driver-worker".to_string(),
            RuntimeClaimLeasePolicy::new(10).expect("explicit lease"),
            clock.clone(),
        );

        assert_eq!(
            driver.try_start_next().await.expect("start first work"),
            RuntimeDriverStart::Started
        );
        runner.entered_paid_effect.notified().await;
        assert_eq!(runner.starts.load(Ordering::SeqCst), 1);

        clock.set(21);
        assert!(driver
            .service_due_deadline()
            .await
            .expect("service persisted deadline while future runs"));
        let first = test_db
            .store
            .get_execution("first")
            .await
            .expect("load first execution")
            .expect("first execution exists");
        assert_eq!(first.status, ExecutionStatus::CompletionUnknown);
        assert!(driver.in_flight.is_some());
        assert_eq!(
            driver
                .try_start_next()
                .await
                .expect("do not start duplicate"),
            RuntimeDriverStart::AlreadyInFlight
        );
        assert_eq!(
            test_db
                .store
                .get_execution("second")
                .await
                .expect("load second execution")
                .expect("second execution exists")
                .attempt_count,
            0
        );

        runner.release_paid_effect.notify_one();
        driver
            .settle_in_flight()
            .await
            .expect("late terminal-write rejection must be contained");
        assert_eq!(
            test_db
                .store
                .get_execution("first")
                .await
                .expect("reload first execution")
                .expect("first execution exists")
                .status,
            ExecutionStatus::CompletionUnknown
        );

        assert_eq!(
            driver
                .try_start_next()
                .await
                .expect("driver continues after late settlement"),
            RuntimeDriverStart::Started
        );
        driver
            .settle_in_flight()
            .await
            .expect("second execution settles normally");
        assert_eq!(runner.starts.load(Ordering::SeqCst), 2);
        assert_eq!(
            test_db
                .store
                .get_execution("second")
                .await
                .expect("reload second execution")
                .expect("second execution exists")
                .status,
            ExecutionStatus::CompletedNoAction
        );
    }
}
