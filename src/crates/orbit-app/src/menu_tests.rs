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
