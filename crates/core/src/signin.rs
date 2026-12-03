//! The safe sign-in flow as resumable steps, so a blocking CLI and an
//! event-driven UI run exactly the same logic:
//!
//! 1. [`Manager::sign_in_blockers`]: show the user what must close (they confirm).
//! 2. [`Manager::begin_sign_in`]: quit those, open only the target profile.
//! 3. [`Manager::poll_sign_in`]: repeat until it returns an account, or the user says done.
//! 4. [`Manager::finish_sign_in`] or [`Manager::cancel_sign_in`]: record and reopen what was closed.

use std::time::Duration;

use serde::Serialize;

use crate::error::{Error, Result};
use crate::manager::Manager;
use crate::model::Target;
use crate::platform::Platform;
use crate::process::{Instance, Owner};

#[derive(Debug, Clone, Serialize)]
pub struct SignInSession {
    pub target: Target,
    /// Instances quit for this sign-in; reopened at the end.
    pub closed: Vec<Instance>,
    /// Account before sign-in; a different value means sign-in finished.
    pub baseline: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SignInOutcome {
    /// Detected account, if any.
    pub account_id: Option<String>,
    /// True when recorded as signed in (detected, or confirmed by the user).
    pub signed_in: bool,
    /// Instances reopened, and failures to reopen.
    pub reopened: Vec<Owner>,
    pub reopen_errors: Vec<(Owner, String)>,
    /// Other profiles signed into the same account.
    pub same_account_as: Vec<String>,
}

impl<P: Platform> Manager<P> {
    /// Quits every other Claude instance (the caller has asked the user),
    /// then opens only the target profile.
    ///
    /// If some instance refuses to quit, the ones that did quit are reopened
    /// and [`Error::Running`] names the one that stayed.
    pub fn begin_sign_in(&self, ident: &str, quit_timeout: Duration) -> Result<SignInSession> {
        let (target, others) = self.sign_in_blockers(ident)?;
        let stuck = self.quit_and_wait(&others, quit_timeout)?;
        let closed: Vec<Instance> = others
            .iter()
            .filter(|i| !stuck.contains(i))
            .cloned()
            .collect();
        if let Some(s) = stuck.first() {
            self.reopen(&closed);
            let who = match &s.owner {
                Owner::Default => "default".to_string(),
                Owner::Profile(slug) => slug.clone(),
                Owner::Unmanaged(d) => d.display().to_string(),
            };
            return Err(Error::Running(who, s.pid));
        }
        let baseline = self.account_id(&target);
        if let Err(e) = self.launch_target(&target) {
            self.reopen(&closed);
            return Err(e);
        }
        Ok(SignInSession {
            target,
            closed,
            baseline,
        })
    }

    /// The new account once sign-in finished; `None` while still waiting.
    pub fn poll_sign_in(&self, s: &SignInSession) -> Option<String> {
        self.account_id(&s.target)
            .filter(|id| s.baseline.as_deref() != Some(id.as_str()))
    }

    /// Ends the flow: records the sign-in when it was detected or the user
    /// confirmed it, reopens closed instances, and checks for a shared account.
    pub fn finish_sign_in(&self, s: SignInSession, user_confirmed: bool) -> Result<SignInOutcome> {
        let account_id = self.poll_sign_in(&s);
        let signed_in = account_id.is_some() || user_confirmed;
        if signed_in {
            self.mark_signed_in(s.target.slug())?;
        }
        let (reopened, reopen_errors) = self.reopen(&s.closed);
        let same_account_as = match &account_id {
            Some(acct) => self
                .list()?
                .into_iter()
                .filter(|v| v.slug() != s.target.slug() && v.account_id.as_deref() == Some(acct))
                .map(|v| v.target.display_name().to_string())
                .collect(),
            None => Vec::new(),
        };
        Ok(SignInOutcome {
            account_id,
            signed_in,
            reopened,
            reopen_errors,
            same_account_as,
        })
    }

    /// Abandons the flow and reopens what was closed. The target profile stays open.
    pub fn cancel_sign_in(&self, s: SignInSession) -> SignInOutcome {
        let (reopened, reopen_errors) = self.reopen(&s.closed);
        SignInOutcome {
            account_id: None,
            signed_in: false,
            reopened,
            reopen_errors,
            same_account_as: Vec::new(),
        }
    }

    fn reopen(&self, closed: &[Instance]) -> (Vec<Owner>, Vec<(Owner, String)>) {
        let mut ok = Vec::new();
        let mut failed = Vec::new();
        for i in closed {
            match self.relaunch(i) {
                Ok(()) => ok.push(i.owner.clone()),
                Err(e) => failed.push((i.owner.clone(), e.to_string())),
            }
        }
        (ok, failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager::CreateOptions;
    use crate::platform::fake::FakePlatform;

    fn setup() -> Manager<FakePlatform> {
        let m = Manager::new(FakePlatform::new()).unwrap();
        m.create("Work", CreateOptions::default()).unwrap();
        m.create("Personal", CreateOptions::default()).unwrap();
        m
    }

    fn sign_in_as(m: &Manager<FakePlatform>, ident: &str, id: &str) {
        let dir = m.data_dir(&m.resolve(ident).unwrap());
        std::fs::write(
            dir.join("config.json"),
            format!(r#"{{"lastKnownAccountUuid":"{id}"}}"#),
        )
        .unwrap();
    }

    fn owners(m: &Manager<FakePlatform>) -> Vec<Owner> {
        m.instances()
            .unwrap()
            .into_iter()
            .map(|i| i.owner)
            .collect()
    }

    #[test]
    fn full_flow_detected() {
        let m = setup();
        m.launch("default").unwrap();
        m.launch("personal").unwrap();
        let s = m.begin_sign_in("work", Duration::from_secs(5)).unwrap();
        assert_eq!(s.closed.len(), 2);
        assert_eq!(
            owners(&m),
            [Owner::Profile("work".into())],
            "only the target runs during sign-in"
        );
        assert_eq!(m.poll_sign_in(&s), None);
        sign_in_as(&m, "work", "acct-w");
        assert_eq!(m.poll_sign_in(&s).as_deref(), Some("acct-w"));
        let out = m.finish_sign_in(s, false).unwrap();
        assert!(out.signed_in);
        assert_eq!(out.reopened.len(), 2);
        assert!(out.same_account_as.is_empty());
        assert_eq!(owners(&m).len(), 3);
        assert!(!m.needs_sign_in(&m.resolve("work").unwrap()));
    }

    #[test]
    fn user_confirmation_without_detection() {
        let m = setup();
        let s = m.begin_sign_in("work", Duration::from_secs(5)).unwrap();
        let out = m.finish_sign_in(s, true).unwrap();
        assert!(out.signed_in && out.account_id.is_none());
    }

    #[test]
    fn not_detected_not_confirmed_is_not_recorded() {
        let m = setup();
        let s = m.begin_sign_in("work", Duration::from_secs(5)).unwrap();
        let out = m.finish_sign_in(s, false).unwrap();
        assert!(!out.signed_in);
        assert!(m.needs_sign_in(&m.resolve("work").unwrap()));
    }

    #[test]
    fn same_account_is_reported() {
        let m = setup();
        sign_in_as(&m, "personal", "same");
        let s = m.begin_sign_in("work", Duration::from_secs(5)).unwrap();
        sign_in_as(&m, "work", "same");
        let out = m.finish_sign_in(s, false).unwrap();
        assert_eq!(out.same_account_as, ["Personal"]);
    }

    #[test]
    fn stubborn_instance_aborts_and_reopens_the_rest() {
        let m = setup();
        m.launch("default").unwrap();
        m.launch("personal").unwrap();
        let stuck = m.instances().unwrap()[0].pid;
        m.platform().make_stubborn(stuck);
        let err = m.begin_sign_in("work", Duration::from_secs(2)).unwrap_err();
        assert!(matches!(err, Error::Running(_, pid) if pid == stuck));
        let mut o = owners(&m);
        o.sort_by_key(|x| format!("{x:?}"));
        assert_eq!(
            o,
            [Owner::Default, Owner::Profile("personal".into())],
            "work not started, personal reopened"
        );
    }

    #[test]
    fn cancel_reopens() {
        let m = setup();
        m.launch("personal").unwrap();
        let s = m.begin_sign_in("work", Duration::from_secs(5)).unwrap();
        let out = m.cancel_sign_in(s);
        assert_eq!(out.reopened, [Owner::Profile("personal".into())]);
        assert_eq!(owners(&m).len(), 2);
    }
}
