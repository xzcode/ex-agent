//! Bounded live notifications. Durable history is supplied by SessionStore, not this channel.
use crate::{CancellationToken, RuntimeEvent};
use agent_protocol::{ErrorKind, ModelError};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::{broadcast, OwnedSemaphorePermit, Semaphore};

#[derive(Clone)]
pub struct EventHub {
    sender: broadcast::Sender<RuntimeEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventCursor {
    pub session_id: String,
    pub run_id: u64,
    pub sequence: u64,
}

#[derive(Clone, Debug)]
pub enum EventDelivery {
    Event(Box<RuntimeEvent>),
    Lagged {
        missed: u64,
        last_seen: Option<EventCursor>,
    },
    Closed,
    Cancelled,
}

pub struct EventSubscription {
    receiver: broadcast::Receiver<RuntimeEvent>,
    last_seen: Option<EventCursor>,
}

impl EventHub {
    /// Tokio rounds the capacity up to a power of two. It is not a history store.
    pub fn new(capacity: usize) -> Result<Self, ModelError> {
        if capacity == 0 || capacity > isize::MAX as usize {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "event channel capacity must be positive and fit in isize",
            ));
        }
        let (sender, _) = broadcast::channel(capacity);
        Ok(Self { sender })
    }

    pub fn subscribe(&self) -> EventSubscription {
        EventSubscription {
            receiver: self.sender.subscribe(),
            last_seen: None,
        }
    }

    /// Returns the number of current listeners. No listeners is a normal condition.
    /// Persistence must succeed before publishing a durable event here.
    pub fn publish(&self, event: RuntimeEvent) -> usize {
        self.sender.send(event).unwrap_or(0)
    }
}

impl EventSubscription {
    pub fn last_seen(&self) -> Option<&EventCursor> {
        self.last_seen.as_ref()
    }

    pub async fn recv(&mut self) -> EventDelivery {
        match self.receiver.recv().await {
            Ok(event) => {
                self.last_seen = Some(EventCursor {
                    session_id: event.session_id.clone(),
                    run_id: event.run_id,
                    sequence: event.sequence,
                });
                EventDelivery::Event(Box::new(event))
            }
            Err(broadcast::error::RecvError::Lagged(missed)) => EventDelivery::Lagged {
                missed,
                last_seen: self.last_seen.clone(),
            },
            Err(broadcast::error::RecvError::Closed) => EventDelivery::Closed,
        }
    }

    /// Cancellation affects this wait only; queued notifications remain available.
    pub async fn recv_or_cancel(&mut self, cancellation: &CancellationToken) -> EventDelivery {
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => EventDelivery::Cancelled,
            delivery = self.recv() => delivery,
        }
    }
}

/// Shared admission control for independent Runtime instances. It grants no execution permission.
#[derive(Clone)]
pub struct RunLimiter {
    semaphore: Arc<Semaphore>,
}

impl RunLimiter {
    pub fn new(max_concurrent_runs: usize) -> Result<Self, ModelError> {
        if max_concurrent_runs == 0 || max_concurrent_runs > Semaphore::MAX_PERMITS {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "concurrent run limit must be positive and within semaphore capacity",
            ));
        }
        Ok(Self {
            semaphore: Arc::new(Semaphore::new(max_concurrent_runs)),
        })
    }

    pub async fn acquire(
        &self,
        cancellation: &CancellationToken,
    ) -> Result<OwnedSemaphorePermit, ModelError> {
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(ModelError::cancelled()),
            permit = self.semaphore.clone().acquire_owned() => permit.map_err(|_| {
                ModelError::new(ErrorKind::Cancelled, "run admission was closed")
            }),
        }
    }
}
