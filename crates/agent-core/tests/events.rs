use agent_core::{
    events::{EventDelivery, EventHub, RunLimiter},
    CancellationToken, RuntimeEvent, RuntimeEventKind,
};
use agent_protocol::ErrorKind;
use std::time::Duration;

fn event(sequence: u64) -> RuntimeEvent {
    RuntimeEvent {
        version: 2,
        session_id: "session".into(),
        run_id: 1,
        turn_id: 1,
        step: 1,
        attempt: 1,
        sequence,
        event: RuntimeEventKind::RunStarted,
    }
}
fn sequence(delivery: EventDelivery) -> u64 {
    match delivery {
        EventDelivery::Event(event) => event.sequence,
        other => panic!("expected event, got {other:?}"),
    }
}

#[tokio::test]
async fn slow_subscriber_receives_explicit_gap_without_blocking_fast_subscriber() {
    let hub = EventHub::new(2).unwrap();
    let mut fast = hub.subscribe();
    let mut slow = hub.subscribe();
    assert_eq!(hub.publish(event(1)), 2);
    assert_eq!(sequence(fast.recv().await), 1);
    assert_eq!(sequence(slow.recv().await), 1);
    for number in 2..=4 {
        hub.publish(event(number));
        assert_eq!(sequence(fast.recv().await), number);
    }
    match slow.recv().await {
        EventDelivery::Lagged { missed, last_seen } => {
            assert_eq!(missed, 1);
            let cursor = last_seen.unwrap();
            assert_eq!(cursor.session_id, "session");
            assert_eq!(cursor.run_id, 1);
            assert_eq!(cursor.sequence, 1);
        }
        other => panic!("missing explicit lag result: {other:?}"),
    }
    assert_eq!(sequence(slow.recv().await), 3);
    assert_eq!(sequence(slow.recv().await), 4);
}

#[tokio::test]
async fn subscription_is_live_only_and_closure_drains_remaining_events() {
    let hub = EventHub::new(4).unwrap();
    assert_eq!(hub.publish(event(1)), 0);
    let mut subscriber = hub.subscribe();
    let publisher = hub.clone();
    publisher.publish(event(2));
    drop(hub);
    drop(publisher);
    assert_eq!(sequence(subscriber.recv().await), 2);
    assert!(matches!(subscriber.recv().await, EventDelivery::Closed));
}

#[tokio::test]
async fn cancelling_a_wait_does_not_discard_an_awaiting_event() {
    let hub = EventHub::new(4).unwrap();
    let mut subscriber = hub.subscribe();
    hub.publish(event(1));
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(matches!(
        subscriber.recv_or_cancel(&cancellation).await,
        EventDelivery::Cancelled
    ));
    assert_eq!(sequence(subscriber.recv().await), 1);
}

#[tokio::test]
async fn run_admission_is_bounded_cancellable_and_permits_are_released() {
    let limiter = RunLimiter::new(1).unwrap();
    let first = limiter.acquire(&CancellationToken::new()).await.unwrap();
    let second = limiter.clone();
    assert!(tokio::time::timeout(
        Duration::from_millis(10),
        second.acquire(&CancellationToken::new())
    )
    .await
    .is_err());
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert_eq!(
        second.acquire(&cancellation).await.unwrap_err().kind,
        ErrorKind::Cancelled
    );
    drop(first);
    let permit = tokio::time::timeout(
        Duration::from_secs(1),
        limiter.acquire(&CancellationToken::new()),
    )
    .await
    .unwrap()
    .unwrap();
    drop(permit);
}

#[test]
fn invalid_channel_and_concurrency_capacities_are_rejected_without_panicking() {
    assert!(EventHub::new(0).is_err());
    assert!(EventHub::new(usize::MAX).is_err());
    assert!(RunLimiter::new(0).is_err());
    assert!(RunLimiter::new(usize::MAX).is_err());
}
