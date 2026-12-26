//! The drafts of experiments in a real lake: a version a text, one draft for
//! one question, the limits, and what becomes of a draft that a person
//! registers.

use tumult_lake::{
    asked_last, draft_definition_id, DraftOf, KeptDraft, NewDraft, Refusal, RegisteredDefinition,
    Store, StoreError, DRAFT_WINDOW_NS, MAX_DRAFTS, MAX_DRAFT_BYTES,
};

const NOW: i64 = 1_800_000_000_000_000_000;

fn lake() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

fn draft(id: &str) -> NewDraft {
    NewDraft {
        id: id.into(),
        kind: "experiment".into(),
        environment: "staging".into(),
        candidate: "cand-1".into(),
        drafted_by: "olga".into(),
        drafted_by_id: "u-olga".into(),
        client: Some("claude-code".into()),
        reasons_json: r#"{"why":[]}"#.into(),
    }
}

/// The definition of `text`, made `at_ns`.
fn definition(text: &str, at_ns: i64) -> RegisteredDefinition {
    let hash = tumult_lake::definition_hash(text);
    RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: "a draft".into(),
        definition_toon: text.into(),
        content_hash: hash,
        registered_at_ns: at_ns,
        registered_by: Some("olga".into()),
    }
}

fn kept(version: i64, made: bool) -> KeptDraft {
    KeptDraft { version, made }
}

fn refusal(result: Result<KeptDraft, StoreError>) -> Refusal {
    match result {
        Err(StoreError::Refused { reason }) => reason,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn the_same_text_is_one_version_and_the_draft_is_what_was_asked_for_last() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let keep = |text: &str, at| {
        writer
            .keep_draft(&draft("draft-1"), &definition(text, at))
            .unwrap()
    };

    assert_eq!(keep("title: a", NOW), kept(1, true));
    assert_eq!(keep("title: a", NOW + 1), kept(1, false));
    assert_eq!(keep("title: b", NOW + 2), kept(2, true));
    let versions = || {
        let reader = store.read_only().unwrap();
        reader.draft_versions("draft-1").unwrap()
    };
    let now = || asked_last(&versions()).unwrap().version;
    assert_eq!(now(), 2);
    // The older text again is what the draft is now, also when the clock of
    // the machine went back.
    assert_eq!(keep("title: a", NOW - 5), kept(1, false));
    assert_eq!(now(), 1);
    assert_eq!(keep("title: a", NOW + 9), kept(1, false));
    assert_eq!(versions()[1].asked_at_ns, NOW + 3, "asked twice is one row");
    assert_eq!(keep("title: b", NOW - 9), kept(2, false));
    assert_eq!(now(), 2);
    assert_eq!(asked_last(&[]), None);

    let versions = versions();
    let texts: Vec<_> = versions
        .iter()
        .map(|v| (v.version, v.definition_toon.as_str(), v.drafted_at_ns))
        .collect();
    assert_eq!(texts, [(2, "title: b", NOW + 2), (1, "title: a", NOW)]);
    assert_ne!(versions[0].content_hash, versions[1].content_hash);
    assert_ne!(versions[0].registry_id, versions[1].registry_id);
    assert_eq!(versions[0].client.as_deref(), Some("claude-code"));
    assert_eq!(versions[0].reasons_json, r#"{"why":[]}"#);
    let reader = store.read_only().unwrap();
    assert_eq!(
        reader.drafts_in(&[]).unwrap(),
        versions,
        "the last one first"
    );
}

#[test]
fn the_drafts_of_an_environment_come_the_newest_first() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    for (at, (id, environment)) in (0..).zip([
        ("draft-1", "staging"),
        ("draft-2", "prod"),
        ("draft-3", "staging"),
    ]) {
        let mut draft = draft(id);
        draft.environment = environment.into();
        let text = definition(&format!("title: {id}"), NOW + at);
        writer.keep_draft(&draft, &text).unwrap();
    }
    let reader = store.read_only().unwrap();
    let ids = |envs: &[&str]| -> Vec<String> {
        let envs: Vec<String> = envs.iter().map(ToString::to_string).collect();
        let found = reader.drafts_in(&envs).unwrap();
        found.into_iter().map(|draft| draft.id).collect()
    };
    assert_eq!(ids(&["staging"]), ["draft-3", "draft-1"]);
    assert_eq!(ids(&[]), ["draft-3", "draft-2", "draft-1"], "every one");
    assert!(ids(&["lab"]).is_empty());
}

/// Files and drafts have a share each, and each says what it is.
#[test]
fn the_list_of_what_can_run_holds_files_and_drafts_and_no_gameday() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    for n in 0..3 {
        let file = definition(&format!("title: file {n}"), NOW + 10 * n);
        writer.register_definition(&file).unwrap();
        let text = definition(&format!("title: draft {n}"), NOW + 10 * n + 5);
        let mut draft = draft(&format!("draft-{n}"));
        draft.environment = if n == 2 { "prod" } else { "staging" }.into();
        writer.keep_draft(&draft, &text).unwrap();
    }
    let day = definition("title: day", NOW + 99);
    writer.register_gameday_definition(&day).unwrap();
    let reader = store.read_only().unwrap();
    let listed = |limit: u32, envs: &[&str]| -> Vec<(i64, serde_json::Value)> {
        let envs: Vec<String> = envs.iter().map(ToString::to_string).collect();
        let rows = reader.runnable_definitions(limit, &envs).unwrap();
        rows.into_iter()
            .map(|row| {
                assert_eq!(row.as_object().unwrap().len(), 6, "{row}");
                (
                    row["registered_at_ns"].as_i64().unwrap() - NOW,
                    row["draft"].clone(),
                )
            })
            .collect()
    };
    let file = serde_json::Value::Null;
    let draft = |id: &str, environment: &str| serde_json::json!({ "id": id, "version": 1, "environment": environment });
    assert_eq!(
        listed(2, &[]),
        [
            (25, draft("draft-2", "prod")),
            (20, file.clone()),
            (15, draft("draft-1", "staging")),
            (10, file.clone()),
        ]
    );
    let of_staging = [
        (15, draft("draft-1", "staging")),
        (10, file.clone()),
        (5, draft("draft-0", "staging")),
        (0, file.clone()),
    ];
    assert_eq!(listed(9, &["staging"])[1..], of_staging);
}

#[test]
fn two_users_who_draft_one_text_have_a_draft_each() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let file = definition("title: file", NOW);
    writer.register_definition(&file).unwrap();
    let text = definition("title: a", NOW);
    writer.keep_draft(&draft("draft-1"), &text).unwrap();
    // A second user asks for the same text later: one definition, two drafts.
    let mut second = draft("draft-2");
    second.drafted_by_id = "u-otto".into();
    let later = definition("title: a", NOW + 1);
    assert_eq!(writer.keep_draft(&second, &later).unwrap(), kept(1, true));

    let reader = store.read_only().unwrap();
    let drafts = reader.draft_definitions().unwrap();
    let id = draft_definition_id(&text.content_hash);
    let first = DraftOf {
        id: "draft-1".into(),
        version: 1,
        environment: "staging".into(),
    };
    assert_eq!(drafts, [(id.clone(), first)].into());
    let of_it = reader.drafts_of_definition(&id).unwrap();
    let ids: Vec<&str> = of_it.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["draft-1", "draft-2"]);
}

#[test]
fn a_file_and_a_draft_with_one_text_are_two_definitions() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let mut file = definition("title: a", NOW);
    file.id = "reg-of-a-file".into();
    writer.register_definition(&file).unwrap();

    for (id, text) in [("draft-1", "title: a"), ("draft-2", "title: b")] {
        let made = writer.keep_draft(&draft(id), &definition(text, NOW));
        assert_eq!(made.unwrap(), kept(1, true));
    }

    let reader = store.read_only().unwrap();
    let found = |text: &str| {
        let hash = tumult_lake::definition_hash(text);
        let file = reader.registry_by_hash(&hash).unwrap();
        file.map(|file| file.id)
    };
    assert_eq!(found("title: a").as_deref(), Some("reg-of-a-file"));
    assert_eq!(found("title: b"), None, "a draft is no file");
    assert_eq!(reader.draft_definitions().unwrap().len(), 2);
    let own = &reader.draft_versions("draft-1").unwrap()[0].registry_id;
    assert_ne!(own, "reg-of-a-file");
    assert_ne!(*own, file.id);
    // The file leads to the draft with its text.
    for id in ["reg-of-a-file", own] {
        let drafts = reader.drafts_of_definition(id).unwrap();
        assert_eq!(drafts.len(), 1, "{id}");
        assert_eq!(drafts[0].id, "draft-1");
    }
}

#[test]
fn a_user_makes_only_so_many_drafts_in_a_day() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    for n in 0..MAX_DRAFTS {
        let text = definition(&format!("title: {n}"), NOW + n);
        writer.keep_draft(&draft("draft-1"), &text).unwrap();
    }
    let one_more = |at| writer.keep_draft(&draft("draft-1"), &definition("title: more", at));

    assert_eq!(
        refusal(one_more(NOW + 100)),
        Refusal::TooManyDrafts { most: MAX_DRAFTS }
    );
    // What the draft is now is still found. An older text again is a row, so
    // it counts. Another user has a share of their own.
    let again = |text: &str| writer.keep_draft(&draft("draft-1"), &definition(text, NOW + 100));
    let last = format!("title: {}", MAX_DRAFTS - 1);
    assert_eq!(again(&last).unwrap(), kept(MAX_DRAFTS, false));
    assert_eq!(
        refusal(again("title: 0")),
        Refusal::TooManyDrafts { most: MAX_DRAFTS }
    );
    let mut other = draft("draft-2");
    other.drafted_by_id = "u-otto".into();
    let theirs = writer.keep_draft(&other, &definition("title: theirs", NOW + 100));
    assert_eq!(theirs.unwrap(), kept(1, true));
    // A day after the first one there is room again, and no second sooner.
    assert_eq!(DRAFT_WINDOW_NS, 24 * 60 * 60 * 1_000_000_000);
    let sooner = one_more(NOW + DRAFT_WINDOW_NS - 1_000_000_000);
    assert_eq!(refusal(sooner), Refusal::TooManyDrafts { most: MAX_DRAFTS });
    let next_day = one_more(NOW + DRAFT_WINDOW_NS).unwrap();
    assert_eq!(next_day, kept(MAX_DRAFTS + 1, true));
}

#[test]
fn a_draft_that_is_too_long_is_not_kept() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let keep = |bytes: usize| {
        let text = "x".repeat(bytes);
        writer.keep_draft(&draft("draft-1"), &definition(&text, NOW))
    };
    let most = MAX_DRAFT_BYTES;
    assert_eq!(refusal(keep(most + 1)), Refusal::DraftTooLong { most });
    assert!(store
        .read_only()
        .unwrap()
        .draft_versions("draft-1")
        .unwrap()
        .is_empty());
    assert_eq!(keep(most).unwrap(), kept(1, true));
}
