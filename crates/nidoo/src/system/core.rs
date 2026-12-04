//! The hub's core background tasks: if one of them ends while the hub runs, the hub
//! exits so Docker restarts it.

use std::future::Future;

use futures_util::future::select_all;
use tokio::task::{JoinError, JoinHandle};

/// A background task the hub cannot run without.
pub struct CoreTask {
    pub name: &'static str,
    pub handle: JoinHandle<()>,
}

/// How a core task ended.
#[derive(Debug, PartialEq, Eq)]
pub struct CoreFailure {
    pub task: &'static str,
    /// The panic message, or "returned".
    pub reason: String,
}

/// Waits for `stop` or the first core task to end. `None` when `stop` came first.
/// `stop` wins a tie, so a clean stop is never counted as a failure.
pub async fn wait_core(
    stop: impl Future<Output = ()>,
    tasks: &mut [CoreTask],
) -> Option<CoreFailure> {
    if tasks.is_empty() {
        stop.await;
        return None;
    }
    let ended = select_all(tasks.iter_mut().map(|t| &mut t.handle));
    tokio::select! {
        biased;
        () = stop => None,
        (result, index, _) = ended => Some(CoreFailure {
            task: tasks[index].name,
            reason: reason(result),
        }),
    }
}

fn reason(result: Result<(), JoinError>) -> String {
    let Err(e) = result else {
        return "returned".into();
    };
    if !e.is_panic() {
        return "cancelled".into();
    }
    let payload = e.into_panic();
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panicked".into()
    }
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn wait_core_reports_a_panic() {
        let mut tasks = [CoreTask {
            name: "t",
            handle: tokio::spawn(async { panic!("boom") }),
        }];
        assert_eq!(
            wait_core(pending(), &mut tasks).await,
            Some(CoreFailure {
                task: "t",
                reason: "boom".into()
            })
        );
    }

    #[tokio::test]
    async fn wait_core_reports_a_return() {
        let mut tasks = [CoreTask {
            name: "t",
            handle: tokio::spawn(async {}),
        }];
        assert_eq!(
            wait_core(pending(), &mut tasks).await,
            Some(CoreFailure {
                task: "t",
                reason: "returned".into()
            })
        );
    }

    #[tokio::test]
    async fn wait_core_returns_none_when_stop_fires_first() {
        let mut tasks = [CoreTask {
            name: "t",
            handle: tokio::spawn(pending::<()>()),
        }];
        assert_eq!(wait_core(ready(()), &mut tasks).await, None);
        tasks[0].handle.abort();
    }

    #[tokio::test]
    async fn wait_core_ignores_an_empty_list() {
        let stop = tokio::time::sleep(Duration::from_millis(10));
        assert_eq!(wait_core(stop, &mut []).await, None);
    }
}
