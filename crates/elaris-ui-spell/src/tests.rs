use super::*;

fn s(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|t| (*t).to_owned()).collect()
}

#[test]
fn regional_variants_and_underscores_match_available_dictionaries() {
    assert_eq!(
        default_languages(&s(&["de-DE", "en-US"]), &s(&["de-AT"])),
        s(&["de-DE", "en-US"]),
        "de-AT should fall back to de-DE when de is not listed"
    );
    assert_eq!(
        default_languages(&s(&["en-GB"]), &s(&["en-AU"])),
        s(&["en-GB"]),
        "en-AU should fall back to en-GB when only en-GB is available"
    );
    assert_eq!(
        default_languages(&s(&["en-US"]), &s(&["en_US"])),
        s(&["en-US"]),
        "underscore separator should match hyphenated dictionary"
    );
    assert_eq!(
        default_languages(&s(&["en_US", "fr-FR"]), &s(&["fr-CA"])),
        s(&["fr-FR", "en_US"]),
        "en-US fallback should match case/underscore variants and preserve the dictionary's own tag"
    );
}

#[test]
fn exact_and_bare_matches_win_over_regional_fallback() {
    assert_eq!(default_languages(&s(&["de-DE", "de", "de-AT"]), &s(&["de-AT"])), s(&["de-AT"]));
    assert_eq!(
        default_languages(&s(&["de-DE", "de"]), &s(&["de-AT"])),
        s(&["de"]),
        "bare base tag wins over another regional variant"
    );
}

#[test]
fn prefix_similar_language_tags_do_not_cross_match() {
    assert_eq!(
        default_languages(&s(&["est-EE", "en-US"]), &s(&["es-MX"])),
        s(&["en-US"]),
        "es must not match est-EE by prefix"
    );
    assert_eq!(
        default_languages(&s(&["eng-GB"]), &s(&["en-AU"])),
        Vec::<String>::new(),
        "en must not match eng-GB by prefix"
    );
}

#[test]
fn chosen_languages_match_case_underscores_and_regional_variants() {
    assert_eq!(
        resolve_languages(&s(&["en-US", "de-DE"]), &s(&["en_us", "de-AT"]), &s(&["fr-FR"])),
        s(&["en-US", "de-DE"])
    );
    assert_eq!(
        resolve_languages(&s(&["en-GB", "en-US"]), &s(&["en-GB", "en-US"]), &s(&[])),
        s(&["en-GB", "en-US"]),
        "explicit selection keeps multiple regional variants of the same language"
    );
    assert_eq!(
        resolve_languages(&s(&["en-US"]), &s(&["fr-FR"]), &s(&["en-AU"])),
        s(&["en-US"]),
        "unmatched chosen list falls back to preferred languages"
    );
}

#[test]
fn dialect_names_normalize_case_and_underscores() {
    assert_eq!(language_name("en_US"), "American English");
    assert_eq!(language_name("en-au"), "Australian English");
}

#[test]
fn pause_typing_schedules_one_wake_and_settles_at_deadline() {
    let mut watch = None;
    // Newly focused field starts settled with no wake.
    assert_eq!(pause::observe(&mut watch, "field", "hello", (5, 5), 1.0), None);
    assert_eq!(pause::tick(&mut watch, 1.0), (None, false));

    // Typing a character hides the caret's word and schedules a wake at now + PAUSE.
    assert_eq!(pause::observe(&mut watch, "field", "hellx", (5, 5), 2.0), Some(5));
    // A repaint with identical text and caret before tick must keep the pending wake intact.
    assert_eq!(pause::observe(&mut watch, "field", "hellx", (5, 5), 2.1), Some(5));
    assert_eq!(pause::tick(&mut watch, 2.1), (Some(2.0 + pause::PAUSE), false));

    // Before the deadline, the pause stays active with no extra wake and no redraw.
    assert_eq!(pause::tick(&mut watch, 2.5), (None, false));
    assert_eq!(pause::observe(&mut watch, "field", "hellx", (5, 5), 2.5), Some(5));

    // Extending the pause by typing again moves the deadline forward; the earlier deadline
    // must not settle the word.
    assert_eq!(pause::observe(&mut watch, "field", "hellxx", (6, 6), 2.6), Some(6));
    assert_eq!(pause::tick(&mut watch, 2.6), (Some(2.6 + pause::PAUSE), false));
    assert_eq!(pause::tick(&mut watch, 3.0), (None, false));
    assert_eq!(pause::observe(&mut watch, "field", "hellxx", (6, 6), 3.0), Some(6));

    // At the new deadline, the pause settles and requests one redraw.
    assert_eq!(pause::tick(&mut watch, 2.6 + pause::PAUSE), (None, true));
    assert_eq!(pause::observe(&mut watch, "field", "hellxx", (6, 6), 4.0), None);
    assert_eq!(pause::tick(&mut watch, 4.0), (None, false));
}

#[test]
fn pause_selection_and_field_switch_stay_settled() {
    let mut watch = None;
    assert_eq!(pause::observe(&mut watch, "a", "teh", (3, 3), 1.0), None);
    assert_eq!(pause::observe(&mut watch, "a", "tehh", (4, 4), 1.5), Some(4));
    // Switching to another field resets the watch to settled with no carried-over wake.
    assert_eq!(pause::observe(&mut watch, "b", "other", (5, 5), 1.6), None);
    assert_eq!(pause::tick(&mut watch, 1.6), (None, false));

    // A non-empty selection after typing does not hide a caret word.
    assert_eq!(pause::observe(&mut watch, "b", "other!", (1, 6), 2.0), None);
}

#[test]
fn pause_caret_moved_clears_pending_wake_and_stale_attempt_is_ignored() {
    use elaris_ui_core::machine::Seq;

    // Watch-level regression: typing schedules a wake, then CaretMoved cancels the pause before
    // tick runs; tick must NOT return the stale scheduled wake.
    let mut watch = None;
    assert_eq!(pause::observe(&mut watch, "field", "teh", (3, 3), 1.0), None);
    assert_eq!(pause::observe(&mut watch, "field", "tehh", (4, 4), 2.0), Some(4));
    assert_eq!(watch.as_ref().unwrap().wake, Some(2.0 + pause::PAUSE));

    // Caret moves without typing -> settles immediately and clears the pending wake.
    assert_eq!(pause::observe(&mut watch, "field", "tehh", (1, 1), 2.1), None);
    assert_eq!(watch.as_ref().unwrap().wake, None);
    assert_eq!(pause::tick(&mut watch, 2.1), (None, false));
    assert_eq!(pause::tick(&mut watch, 3.5), (None, false));

    // Already-due typing pause settles directly on tick without handing out an expired wake.
    assert_eq!(pause::observe(&mut watch, "field", "tehhh", (5, 5), 4.0), Some(5));
    assert_eq!(pause::tick(&mut watch, 5.5), (None, true));
    assert_eq!(watch.as_ref().unwrap().wake, None);

    // State-machine-level Attempt fencing: stale tick from an earlier typing attempt after
    // CaretMoved + re-typing must be ignored even when `now` is past the new deadline.
    let mut seq = Seq::default();
    let (p1, eff1) = pause::step(&mut seq, pause::Pause::Settled, pause::Event::Typed { caret: 3, now: 1.0 });
    let Some(pause::Effect::WakeAt { attempt: a1, at: due1 }) = eff1 else { panic!("expected WakeAt") };
    assert_eq!(due1, 1.0 + pause::PAUSE);

    let (p2, eff2) = pause::step(&mut seq, p1, pause::Event::CaretMoved);
    assert_eq!(p2, pause::Pause::Settled);
    assert_eq!(eff2, Some(pause::Effect::Redraw));

    let (p3, eff3) = pause::step(&mut seq, p2, pause::Event::Typed { caret: 4, now: 1.5 });
    let Some(pause::Effect::WakeAt { attempt: a2, at: due2 }) = eff3 else { panic!("expected second WakeAt") };
    assert_ne!(a1, a2);
    assert_eq!(due2, 1.5 + pause::PAUSE);

    // Stale wake from a1 arrives after CaretMoved and even past due2 -> must be ignored.
    let (after_stale, stale_eff) = pause::step(&mut seq, p3, pause::Event::Tick { attempt: a1, now: 10.0 });
    assert_eq!(after_stale, p3);
    assert_eq!(stale_eff, None);

    // Matching wake for a2 before due2 stays typing; at due2 settles.
    let (before_due, early_eff) = pause::step(&mut seq, p3, pause::Event::Tick { attempt: a2, now: due2 - 0.1 });
    assert_eq!(before_due, p3);
    assert_eq!(early_eff, None);
    let (settled, due_eff) = pause::step(&mut seq, p3, pause::Event::Tick { attempt: a2, now: due2 });
    assert_eq!(settled, pause::Pause::Settled);
    assert_eq!(due_eff, Some(pause::Effect::Redraw));
}

#[test]
fn learn_bumps_generation_and_known_eviction_rechecks_open_line_words() {
    let before = generation();
    learn("elaris_test_word_never_used");
    assert!(generation() > before);

    WORDS.with_borrow_mut(|w| {
        *w = Words { generation: generation(), ..Words::default() };
        for i in 0..MAX_WORDS {
            w.known.insert(format!("w{i}").into_boxed_str(), Box::new([]));
        }
        w.known.insert("w0".into(), Box::new([(0, 2)]));
    });
    let _ = by_words("w0 brandnewword", None);
    WORDS.with_borrow(|w| {
        if platform::OFF_THREAD {
            assert!(w.asked.contains("w0"));
            assert!(w.asked.contains("brandnewword"));
        } else {
            assert!(w.known.contains_key("w0"));
            assert!(w.known.contains_key("brandnewword"));
        }
    });
}
