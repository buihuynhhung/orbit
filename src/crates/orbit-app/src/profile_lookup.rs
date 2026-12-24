//! One local observation per menu opening. Only the matched profile ID survives the lookup.
use orbit_core::profiles::ContextProfiles;
use std::sync::mpsc;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

const BUDGET: Duration = Duration::from_millis(25);

#[derive(Default)]
pub(super) struct Lookup {
    worker: Option<JoinHandle<()>>,
}

type Foreground = Option<(String, bool)>;

fn stable_program(mut read: impl FnMut() -> Foreground) -> Option<String> {
    let (name, blocked) = read()?;
    if blocked || name.trim().is_empty() || name.contains(char::REPLACEMENT_CHARACTER) {
        return None;
    }
    let (again, blocked) = read()?;
    (!blocked && again == name).then_some(name)
}

/// Use the same complete executable name as the picker, independently of menu profiles.
pub(super) fn verified_program(hwnd: isize) -> Option<String> {
    use crate::sys::{input, keys};
    if hwnd == 0 || keys::grab_foreground() != hwnd {
        return None;
    }
    let name = stable_program(input::profile_foreground)?;
    (keys::grab_foreground() == hwnd).then_some(name)
}

impl Lookup {
    pub(super) fn on_open(&mut self, profiles: &ContextProfiles) -> Option<String> {
        self.detect(profiles, BUDGET, crate::sys::input::profile_foreground)
    }

    fn detect(
        &mut self,
        profiles: &ContextProfiles,
        budget: Duration,
        read: impl FnMut() -> Foreground + Send + 'static,
    ) -> Option<String> {
        if !profiles.enabled || profiles.profiles.iter().all(|p| p.applications.is_empty()) {
            return None;
        }
        // A stuck native call must not accumulate threads or queue later opens.
        if self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            return None;
        }
        let start = Instant::now();
        let (tx, rx) = mpsc::channel();
        self.worker = Some(
            Builder::new()
                .spawn(move || {
                    let _ = tx.send(stable_program(read));
                })
                .ok()?,
        );
        // Each call owns its receiver. A late worker cannot update this or any later menu.
        let name = rx
            .recv_timeout(budget.checked_sub(start.elapsed())?)
            .ok()??;
        if start.elapsed() > budget {
            return None;
        }
        profiles.matching_profile(&name).map(|p| p.id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbit_core::profiles::Profile;

    fn configured() -> ContextProfiles {
        ContextProfiles {
            enabled: true,
            profiles: vec![Profile {
                id: "code".into(),
                name: "Coding".into(),
                applications: vec!["editor".into()],
                action_ids: vec!["fix".into()],
            }],
        }
    }

    #[test]
    fn profile_requires_two_consistent_accessible_samples() {
        let good = Some(("editor".to_owned(), false));
        for bad in [
            None,
            Some((" ".into(), false)),
            Some(("editor".into(), true)),
            Some(("chat".into(), false)),
        ] {
            for pair in [[good.clone(), bad.clone()], [bad, good.clone()]] {
                let mut samples = pair.into_iter();
                assert_eq!(stable_program(|| samples.next().unwrap()), None);
            }
        }
    }

    #[test]
    fn profile_off_or_unassigned_never_starts_a_worker() {
        let mut lookup = Lookup::default();
        let mut cfg = configured();
        cfg.enabled = false;
        assert_eq!(lookup.detect(&cfg, BUDGET, || panic!()), None);
        cfg.enabled = true;
        cfg.profiles[0].applications.clear();
        assert_eq!(lookup.detect(&cfg, BUDGET, || panic!()), None);
        assert!(lookup.worker.is_none());
    }

    #[test]
    fn profile_timeout_drops_late_result_and_bounds_workers() {
        let mut lookup = Lookup::default();
        let cfg = configured();
        let (release, gate) = mpsc::channel();
        let mut wait = Some(gate);
        assert_eq!(
            lookup.detect(&cfg, BUDGET, move || {
                if let Some(rx) = wait.take() {
                    rx.recv_timeout(Duration::from_secs(2)).unwrap();
                }
                Some(("editor".into(), false))
            }),
            None
        );
        let worker = lookup.worker.as_ref().unwrap().thread().id();
        assert_eq!(lookup.detect(&cfg, BUDGET, || panic!()), None);
        assert_eq!(lookup.worker.as_ref().unwrap().thread().id(), worker);
        release.send(()).unwrap();
        lookup.worker.take().unwrap().join().unwrap();
        let ample = Duration::from_secs(2);
        assert_eq!(
            lookup.detect(&cfg, ample, || Some(("chat".into(), false))),
            None
        );
        lookup.worker.take().unwrap().join().unwrap();
        assert_eq!(
            lookup
                .detect(&cfg, ample, || Some(("Editor".into(), false)))
                .as_deref(),
            Some("code")
        );
    }
}
