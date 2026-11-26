// src/service_pool.rs

use tokio::sync::{Mutex, MutexGuard, Notify};
use crate::endpoint::LlmEndpoint;

#[derive(Debug)]
pub struct Backend {
    pub endpoint: LlmEndpoint,
    pub state   : BackendState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendState {
    Idle,
    Busy,
}

pub struct PoolState {
    pub backends    : Vec<Backend>,
    pub next_index  : usize,
}

pub struct ServicePool {
    pub name     : String,
    pub state    : Mutex<PoolState>,
    pub available: Notify,
}

impl ServicePool {

    pub fn new(
        name     : impl Into<String>,
        endpoints: Vec<LlmEndpoint>,
    ) -> Result<Self, String> {

        let name = name.into();

        if endpoints.is_empty() {
            return Err(format!(
                "service pool '{}' has no backends",
                name
            ));
        }

        let backends = endpoints
            .into_iter()
            .map(|endpoint| Backend {
                endpoint,
                state: BackendState::Idle,
            })
            .collect();

        Ok(Self {
            name,
            state: Mutex::new(PoolState {
                backends,
                next_index: 0,
            }),
            available: Notify::new(),
        })
    }

    async fn try_acquire(&self) -> Option<(usize, LlmEndpoint)> {
        let mut state: MutexGuard<'_, PoolState> = self.state.lock().await;
        let count    : usize                     = state.backends.len();

        if count == 0 {return None;}

        let start: usize = state.next_index;

        for offset in 0..count {
            let index = (start + offset) % count;

            if state.backends[index].state == BackendState::Idle {
                state.backends[index].state = BackendState::Busy;
                state.next_index = (index + 1) % count;

                return Some((
                    index,
                    state.backends[index].endpoint.clone(),
                ));
            }
        }

        None
    }

    pub async fn acquire(&self) -> (usize, LlmEndpoint) {
        loop {
            if let Some(backend) = self.try_acquire().await {
                return backend;
            }

            self.available.notified().await;
        }
    }

    pub async fn release(&self, index: usize) {
        {
            let mut state: MutexGuard<'_, PoolState> = self.state.lock().await;

            if let Some(backend) = state.backends.get_mut(index) {
                backend.state = BackendState::Idle;
            }
        }

        self.available.notify_one();

    }
}