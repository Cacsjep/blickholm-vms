//! Passing everything between two connections, such as a browser and a recording server.

use super::{Closed, ClosedBy, Sender, WebSocket, code};

/// How two joined connections ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    /// Whether the first one ended first, and the second was closed because of it.
    pub first: bool,
    /// Why that one ended.
    pub closed: Closed,
}

/// Copies messages both ways, unread, until one connection ends, then closes the other one.
/// The code and the reason of a goodbye are passed on; for an end without one the other side is
/// told [`code::FAILED`].
///
/// Nothing is dropped: a slow side holds the other one back. In each direction one message is
/// received, one waits and one is being passed on, besides the queue of [`super::Limits`].
pub async fn join(mut first: WebSocket, mut second: WebSocket) -> Joined {
    let (to_first, to_second) = (first.sender(), second.sender());
    let joined = tokio::select! {
        (own, closed) = copy(&mut first, &to_second) => Joined { first: own, closed },
        (own, closed) = copy(&mut second, &to_first) => Joined { first: !own, closed },
    };
    let (code, reason) = passed_on(&joined.closed);
    tokio::join!(first.close(code, reason), second.close(code, reason));
    joined
}

/// Copies until one of the two ends. `true` when it is `from`.
async fn copy(from: &mut WebSocket, to: &Sender) -> (bool, Closed) {
    loop {
        match from.receive().await {
            Ok(message) => {
                if to.send(message).await.is_err() {
                    return (false, to.why());
                }
            }
            Err(closed) => return (true, closed),
        }
    }
}

/// What the other connection is told.
fn passed_on(closed: &Closed) -> (u16, &str) {
    match (closed.by, closed.code) {
        (ClosedBy::Them, code) => (code, closed.reason.as_str()),
        // The service itself closed it, and says the same to both.
        (ClosedBy::Us, code::NORMAL | code::GOING_AWAY | 4000..) => {
            (closed.code, closed.reason.as_str())
        }
        // Whoever broke a rule was told so; the other side did nothing wrong.
        (ClosedBy::Us | ClosedBy::Nobody, _) => {
            (code::FAILED, "The other half of the connection ended.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goodbye_is_passed_on_and_a_break_is_not() {
        let told = |by, code| {
            let reason = "why".to_owned();
            passed_on(&Closed { code, reason, by }).0
        };
        assert_eq!(told(ClosedBy::Them, 4001), 4001);
        assert_eq!(told(ClosedBy::Them, code::NONE), code::NONE);
        assert_eq!(told(ClosedBy::Us, code::GOING_AWAY), code::GOING_AWAY);
        assert_eq!(told(ClosedBy::Us, code::TOO_LARGE), code::FAILED);
        assert_eq!(told(ClosedBy::Nobody, code::BROKEN), code::FAILED);
    }
}
