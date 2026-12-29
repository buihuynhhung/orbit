use super::*;
use orbit_core::settings::validate_settings_with_current;

fn settings() -> Settings {
    validate_settings_with_current(
        &json!({
            "customActions":[{"id":"short","parent":"fix","label":"Short","prompt":"Shorter"}],
            "contextProfiles":{"enabled":true,"profiles":[
                {"id":"work","name":"Work","applications":["editor"],"actionIds":["fix","explain"]},
                {"id":"talk","name":"Talk","applications":["chat"],"actionIds":["explain","fix"]}
            ]}
        }),
        &Settings::default(),
    )
    .unwrap()
}

fn ids(state: &RingState) -> Vec<&str> {
    state.items.iter().map(|a| a.id.as_str()).collect()
}

/// Synthetic CPU baseline only. No OS hotkey, foreground probe, WebView or provider.
#[test]
#[ignore = "manual local timing of warm menu preparation"]
fn warm_ring_prepare_baseline() {
    let mut state = RingState::default();
    for (name, cfg, profile) in [
        ("fresh", Settings::default(), None),
        ("profile", settings(), Some("work")),
        (
            "smart",
            Settings {
                smart_ring: true,
                ..Settings::default()
            },
            None,
        ),
        (
            "smart-profile",
            Settings {
                smart_ring: true,
                ..settings()
            },
            Some("work"),
        ),
    ] {
        let mut samples = Vec::with_capacity(1000);
        for i in 0..1100 {
            let start = Instant::now();
            state.prepare(&cfg, profile.map(str::to_owned), None);
            std::hint::black_box(&state.items);
            let elapsed = start.elapsed().as_nanos();
            if i >= 100 {
                samples.push(elapsed);
            }
        }
        samples.sort_unstable();
        println!(
            "warm RingState::prepare {name} n=1000 p50={}ns p95={}ns",
            samples[499], samples[949]
        );
        assert_eq!(
            state.items[0].id,
            if profile.is_some() {
                "fix"
            } else if cfg.smart_ring {
                "@ask"
            } else {
                "translate"
            }
        );
    }
}

#[test]
fn ring_reopen_matches_current_application_and_discards_old_selection() {
    let cfg = settings();
    let mut state = RingState::default();
    for (app, first) in [
        ("editor", "fix"),
        ("chat", "explain"),
        ("unknown", "translate"),
    ] {
        let old = state.open_id;
        let profile = cfg
            .context_profiles
            .matching_profile(app)
            .map(|p| p.id.clone());
        state.prepare(&cfg, profile, None);
        assert!(!state.apply_capture(old, "word"));
        assert_eq!(ids(&state)[0], first);
    }
}

#[test]
fn profile_menu_switches_only_at_open_and_keeps_children_and_tools() {
    let cfg = settings();
    let mut state = RingState::default();
    state.prepare(&cfg, Some("work".into()), None);
    assert_eq!(ids(&state), ["fix", "explain", "screenshot", "ocr"]);
    assert_eq!(state.items[0].subs[0].id, "short");
    assert!(!state.apply_capture(state.open_id, "word"));
    assert_eq!(ids(&state)[0], "fix");
    let old = state.open_id;
    state.prepare(&cfg, Some("talk".into()), None);
    assert_eq!(ids(&state), ["explain", "fix", "screenshot", "ocr"]);
    assert!(!state.apply_capture(old, "word"));
    let counts: Vec<_> = state.items.iter().map(|a| a.subs.len()).collect();
    assert_eq!(step(&counts, (1, None), true), (1, Some(0)));
    assert_eq!(step(&counts, (1, Some(0)), false), (1, None));
}

#[test]
fn profile_menu_hidden_actions_restore_global_order_when_empty() {
    let mut cfg = settings();
    let mut state = RingState::default();
    for id in ["fix", "explain"] {
        cfg.builtin_overrides.entry(id.into()).or_default().hidden = Some(true);
        state.prepare(&cfg, Some("work".into()), None);
        if id == "fix" {
            assert_eq!(ids(&state), ["explain", "screenshot", "ocr"]);
        } else {
            assert!(state.apply_capture(state.open_id, "word"));
            assert_eq!(ids(&state)[0], "synonyms");
        }
    }
}

#[test]
fn profile_menu_ocr_preserves_order_without_tools() {
    let mut state = RingState::default();
    state.prepare(&settings(), Some("work".into()), Some("word"));
    assert_eq!(ids(&state), ["fix", "explain"]);
    state.prepare(&settings(), None, Some("word"));
    assert_eq!(ids(&state)[0], "explain");
    assert!(!ids(&state).contains(&"ocr"));
}

#[test]
fn profile_menu_fallback_keeps_global_capture_guards() {
    let mut cfg = settings();
    let mut state = RingState::default();
    state.prepare(&cfg, Some("work".into()), None);
    let old = state.open_id;
    for candidate in [None, Some("missing".into()), Some("work".into())] {
        cfg.context_profiles.enabled = candidate.as_deref() != Some("work");
        state.prepare(&cfg, candidate, None);
        assert_eq!(ids(&state)[0], "translate");
        assert!(!state.apply_capture(old, "word"));
        assert!(!state.apply_capture(state.open_id, ""));
        assert!(state.apply_capture(state.open_id, "word"));
        assert_eq!(ids(&state)[0], "explain");
        state.touched = true;
        assert!(!state.apply_capture(state.open_id, "A longer sentence here."));
    }
}

#[test]
fn ring_bridge_binds_generation_and_exact_ids() {
    let mut state = RingState::default();
    state.prepare(&settings(), Some("work".into()), None);
    let msg = json!({"invocation":state.open_id,"a":["fix","short",false]});
    assert_eq!(state.resolve_pick(&msg), Some((0, Some(0))));
    for a in [
        json!([0, 0]),
        json!(["fix", "missing"]),
        json!(["explain", "short"]),
        json!(["fix", false]),
        json!(["missing", null]),
    ] {
        assert_eq!(
            state.resolve_pick(&json!({"invocation":state.open_id,"a":a})),
            None
        );
    }
    state.prepare(&settings(), Some("talk".into()), None);
    assert_eq!(state.resolve_pick(&msg), None);
}

#[tokio::test]
async fn scoped_ring_events_survive_pick_but_not_cancel_or_reopen() {
    let job = pipeline::Invocation {
        id: 7,
        cancel: CancellationToken::new(),
    };
    let mut state = RingState {
        job: Some(job.clone()),
        ..Default::default()
    };
    let scoped = |ev| Ev::Scoped(7, Box::new(ev));
    state.open_id += 1; // menu hidden on pick
    assert!(state
        .accept_event(scoped(Ev::Partial("live".into())))
        .is_some());
    job.cancel.cancel();
    for id in [7, 8] {
        if id == 8 {
            state.job = Some(pipeline::Invocation {
                id,
                cancel: CancellationToken::new(),
            });
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        for event in [
            Ev::AskText(tx, None),
            Ev::Partial("old".into()),
            Ev::ShowPopup(
                Popup::Error {
                    action: "fix".into(),
                    message: "old".into(),
                    provider: "test".into(),
                    fix: false,
                },
                None,
            ),
            Ev::ClosePopup,
            Ev::ShowPopup(
                Popup::Confirm {
                    id: 2,
                    action: "fix".into(),
                    provider: "test".into(),
                    to: "example.invalid".into(),
                },
                None,
            ),
            Ev::ShowPopup(
                Popup::Result {
                    action: "fix".into(),
                    text: "old".into(),
                    route: "local".into(),
                    before: None,
                    replace: None,
                },
                None,
            ),
        ] {
            assert!(state.accept_event(scoped(event)).is_none());
        }
        assert!(rx.await.is_err());
    }
}

#[test]
fn smart_ring_orders_and_freezes_across_capture_and_pages() {
    let cfg = Settings {
        smart_ring: true,
        ..settings()
    };
    let mut state = RingState::default();
    state.prepare(&cfg, None, None);
    assert_eq!(ids(&state), ["@ask", "@write", "fix", "rewrite", "@more"]);
    assert!(state.apply_capture(state.open_id, "const x = call();"));
    assert_eq!(
        ids(&state),
        ["explain", "fix", "summarize", "rewrite", "@more"]
    );
    state.prepare(&cfg, Some("talk".into()), None);
    assert!(state.apply_capture(state.open_id, "Hi there"));
    assert_eq!(ids(&state)[..2], ["explain", "fix"]);
    state.prepare(&cfg, None, Some("const x = call();"));
    assert_eq!(ids(&state)[..2], ["translate", "summarize"]);
    state.prepare(&cfg, None, None);
    state.touched = true;
    state.apply_capture(state.open_id, "const x = call();");
    assert_eq!(ids(&state)[0], "@ask");
}

#[test]
fn smart_pages_use_stable_ids_for_digits_children_and_back() {
    let cfg = Settings {
        smart_ring: true,
        ..settings()
    };
    let mut state = RingState::default();
    state.prepare(&cfg, None, None);
    let first = state.open_id;
    assert_eq!(state.capture, CaptureState::Reading);
    let more = json!({"invocation":first,"a":["@more",null]});
    let (digit, sub) = state.resolve_pick(&more).unwrap();
    assert_eq!((digit, sub), (4, None));
    let id = state.items[digit].id.clone();
    assert!(state.change_page(&id));
    assert!(state.resolve_pick(&more).is_none());
    let page = state.items.clone();
    assert!(state.finish_capture(Some("const a = f();")));
    assert_eq!(state.capture, CaptureState::Selection);
    assert_eq!(state.items, page);
    assert!(!state.finish_capture(None));
    assert!(state.change_page("@back"));
    assert_eq!(state.items[2].id, "fix");
    assert_eq!(
        state.resolve_pick(&json!({"invocation":state.open_id,"a":["fix","short",true]})),
        Some((2, Some(0)))
    );
    assert!(!state.change_page("@back"));
    assert!(state
        .resolve_pick(&json!({"invocation":first,"a":["fix","short"]}))
        .is_none());
}

#[test]
fn smart_capture_keeps_unavailable_distinct_from_empty_and_respects_profiles() {
    let mut cfg = Settings {
        smart_ring: true,
        ..settings()
    };
    let mut state = RingState::default();
    for (input, status) in [
        (None, CaptureState::Unavailable),
        (Some(""), CaptureState::Empty),
    ] {
        state.prepare(&cfg, None, None);
        assert!(state.finish_capture(input));
        assert_eq!(state.capture, status);
        assert_eq!(ids(&state)[..2], ["@ask", "@write"]);
    }
    cfg.builtin_overrides
        .entry("fix".into())
        .or_default()
        .hidden = Some(true);
    state.prepare(&cfg, Some("work".into()), None);
    state.finish_capture(Some("Subject: test"));
    assert_eq!(ids(&state)[0], "explain");
    assert!(!state.library.iter().any(|a| a.id == "fix"));
    state.prepare(&cfg, Some("missing".into()), None);
    state.finish_capture(Some("Subject: test"));
    assert_eq!(ids(&state)[0], "rewrite");
}
