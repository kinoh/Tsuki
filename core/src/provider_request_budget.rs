use serde::Serialize;
use std::fmt;
use std::sync::{Arc, Mutex};

/// The chargeable operation constrained by an experiment budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProviderRequestBudgetUnit {
    PaidProviderRequest,
}

/// The immutable declaration made before an experiment can issue paid requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct ProviderRequestBudgetDeclaration {
    pub(crate) unit: ProviderRequestBudgetUnit,
    pub(crate) limit: usize,
}

impl ProviderRequestBudgetDeclaration {
    pub(crate) fn paid_provider_requests(limit: usize) -> Self {
        Self {
            unit: ProviderRequestBudgetUnit::PaidProviderRequest,
            limit,
        }
    }
}

/// A consistent view of an experiment's declared provider-request allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct ProviderRequestBudgetSnapshot {
    pub(crate) unit: ProviderRequestBudgetUnit,
    pub(crate) limit: usize,
    pub(crate) consumed: usize,
    pub(crate) remaining: usize,
}

#[derive(Clone)]
pub(crate) struct ProviderRequestBudget {
    state: Arc<Mutex<ProviderRequestBudgetState>>,
}

#[derive(Debug, Clone, Copy)]
struct ProviderRequestBudgetState {
    declaration: ProviderRequestBudgetDeclaration,
    consumed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderRequestBudgetExhausted {
    snapshot: ProviderRequestBudgetSnapshot,
}

impl ProviderRequestBudgetExhausted {
    pub(crate) fn snapshot(&self) -> ProviderRequestBudgetSnapshot {
        self.snapshot
    }
}

impl fmt::Display for ProviderRequestBudgetExhausted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "provider request budget exhausted: unit={:?} limit={} consumed={} remaining={}",
            self.snapshot.unit,
            self.snapshot.limit,
            self.snapshot.consumed,
            self.snapshot.remaining
        )
    }
}

impl std::error::Error for ProviderRequestBudgetExhausted {}

impl ProviderRequestBudget {
    pub(crate) fn new(declaration: ProviderRequestBudgetDeclaration) -> Self {
        Self {
            state: Arc::new(Mutex::new(ProviderRequestBudgetState {
                declaration,
                consumed: 0,
            })),
        }
    }

    /// Reserves one paid provider request before transport is invoked.
    ///
    /// The reservation is irreversible. A provider could charge a request whose
    /// network result is unknown, so transport failures must not restore capacity.
    pub(crate) fn reserve(
        &self,
    ) -> Result<ProviderRequestBudgetSnapshot, ProviderRequestBudgetExhausted> {
        let mut state = self
            .state
            .lock()
            .expect("provider request budget lock poisoned");
        if state.consumed >= state.declaration.limit {
            return Err(ProviderRequestBudgetExhausted {
                snapshot: snapshot_for(*state),
            });
        }
        state.consumed += 1;
        Ok(snapshot_for(*state))
    }

    pub(crate) fn snapshot(&self) -> ProviderRequestBudgetSnapshot {
        let state = self
            .state
            .lock()
            .expect("provider request budget lock poisoned");
        snapshot_for(*state)
    }
}

fn snapshot_for(state: ProviderRequestBudgetState) -> ProviderRequestBudgetSnapshot {
    ProviderRequestBudgetSnapshot {
        unit: state.declaration.unit,
        limit: state.declaration.limit,
        consumed: state.consumed,
        remaining: state.declaration.limit.saturating_sub(state.consumed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn concurrent_reservations_stop_at_the_declared_limit() {
        let budget =
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(7));
        let handles = (0..32)
            .map(|_| {
                let budget = budget.clone();
                thread::spawn(move || budget.reserve().is_ok())
            })
            .collect::<Vec<_>>();

        let reservations = handles
            .into_iter()
            .filter_map(|handle| {
                handle
                    .join()
                    .expect("reservation thread must not panic")
                    .then_some(())
            })
            .count();

        assert_eq!(reservations, 7);
        assert_eq!(
            budget.snapshot(),
            ProviderRequestBudgetSnapshot {
                unit: ProviderRequestBudgetUnit::PaidProviderRequest,
                limit: 7,
                consumed: 7,
                remaining: 0,
            }
        );
        let exhausted = budget.reserve().expect_err("limit must remain exhausted");
        assert_eq!(exhausted.snapshot(), budget.snapshot());
    }
}
