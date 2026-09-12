use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use crate::app_state::AppState;
use crate::application::execution_service::{
    process_next_runtime_execution, recover_stale_runtime_executions,
    wait_for_runtime_execution_work, ExecutionClock, RuntimeExecutionClaimRequest,
    SystemExecutionClock, RUNTIME_EXECUTION_KIND,
};
use crate::execution_store::{ExecutionStore, StaleRecoveryResult};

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
    recover_and_log(&state, clock.now_ms()?).await?;

    let worker_id = format!("runtime-worker-{}", Uuid::new_v4());
    tokio::spawn(async move {
        if let Err(error) =
            run_runtime_execution_worker(state, worker_id.clone(), lease_policy, clock).await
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
    state: AppState,
    worker_id: String,
    lease_policy: RuntimeClaimLeasePolicy,
    clock: Arc<dyn ExecutionClock>,
) -> Result<(), String> {
    loop {
        loop {
            let claimed_at_ms = clock.now_ms()?;
            let claim_token = Uuid::new_v4().to_string();
            let request = RuntimeExecutionClaimRequest {
                worker_id: worker_id.clone(),
                claim_token,
                claimed_at_ms,
                lease_expires_at_ms: lease_policy.expires_at(claimed_at_ms)?,
            };
            let Some(execution) =
                process_next_runtime_execution(&state, request, clock.clone()).await?
            else {
                break;
            };
            println!(
                "RUNTIME_EXECUTION_FINISHED worker_id={} execution_id={} status={} attempt_count={}",
                worker_id,
                execution.execution_id,
                execution.status.as_str(),
                execution.attempt_count
            );
        }

        let now_ms = clock.now_ms()?;
        let next_deadline = ExecutionStore::new(state.services.db.clone())
            .earliest_running_lease_expiry(RUNTIME_EXECUTION_KIND)
            .await
            .map_err(|error| error.to_string())?;
        match next_deadline {
            Some(deadline_ms) if deadline_ms <= now_ms => {
                recover_and_log(&state, now_ms).await?;
            }
            Some(deadline_ms) => {
                let delay_ms = u64::try_from(deadline_ms - now_ms).map_err(|_| {
                    format!(
                        "runtime execution lease delay is invalid: now_ms={now_ms} deadline_ms={deadline_ms}"
                    )
                })?;
                tokio::select! {
                    _ = wait_for_runtime_execution_work() => {}
                    _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {
                        recover_and_log(&state, clock.now_ms()?).await?;
                    }
                }
            }
            None => wait_for_runtime_execution_work().await,
        }
    }
}

async fn recover_and_log(state: &AppState, now_ms: i64) -> Result<(), String> {
    let result = recover_stale_runtime_executions(state, now_ms).await?;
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
    use super::RuntimeClaimLeasePolicy;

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
}
