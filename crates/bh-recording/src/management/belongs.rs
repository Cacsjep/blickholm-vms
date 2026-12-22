//! What the other features ask of the link: which management server this one belongs to, and
//! whether that one accepted it.

use std::sync::Arc;

use bh_model::fingerprint::Fingerprint;
use tokio::sync::watch;

use super::{Link, LinkState, Shared, Target};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Standing {
    /// No management server is set.
    Alone,
    /// It cannot be asked for anything now, but what it said last still counts.
    Waits(Target),
    Accepted(Target),
}

/// Clones look at the same link.
#[derive(Clone)]
pub(crate) struct Belonging(Arc<watch::Sender<Link>>);

impl Belonging {
    pub(super) fn new(shared: &Shared) -> Self {
        Self(Arc::clone(&shared.link))
    }

    pub(crate) fn standing(&self) -> Standing {
        standing(&self.0.borrow())
    }

    /// Waits until it is another one than `known`.
    pub(crate) async fn differs_from(&self, known: &Standing) {
        let mut news = self.0.subscribe();
        // The only error is a sender that is gone, and `self` holds it.
        let _ = news.wait_for(|link| standing(link) != *known).await;
    }

    /// Whether a caller with this certificate is the management server of this one. One that
    /// cannot be reached from here may still ask.
    pub(crate) fn is_ours(&self, shown: &Fingerprint) -> bool {
        let link = self.0.borrow();
        let is_known = link
            .target
            .as_ref()
            .is_some_and(|target| target.fingerprint == *shown);
        is_known && !matches!(link.state, LinkState::Pending | LinkState::Refused)
    }
}

fn standing(link: &Link) -> Standing {
    match &link.target {
        None => Standing::Alone,
        Some(target) if link.state == LinkState::Accepted => Standing::Accepted(target.clone()),
        Some(target) => Standing::Waits(target.clone()),
    }
}

#[cfg(test)]
impl Belonging {
    /// One that stays as it is.
    pub(crate) fn fixed(target: Option<Target>, is_accepted: bool) -> Self {
        let mut link = Link::new(target, 0);
        if is_accepted {
            link.state = LinkState::Accepted;
        }
        Self(Arc::new(watch::Sender::new(link)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{fingerprint, target};
    use super::*;

    #[test]
    fn only_the_management_server_is_let_in() {
        let ours = Belonging::fixed(Some(target()), true);
        assert_eq!(ours.standing(), Standing::Accepted(target()));
        assert!(ours.is_ours(&target().fingerprint));
        assert!(!ours.is_ours(&fingerprint("cd")));
        let away = Belonging::fixed(Some(target()), false);
        assert_eq!(away.standing(), Standing::Waits(target()));
        assert!(away.is_ours(&target().fingerprint));
        away.0.send_modify(|link| link.state = LinkState::Refused);
        assert!(!away.is_ours(&target().fingerprint));
        let alone = Belonging::fixed(None, false);
        assert_eq!(alone.standing(), Standing::Alone);
        assert!(!alone.is_ours(&target().fingerprint));
    }
}
