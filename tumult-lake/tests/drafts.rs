//! The drafts of experiments in a real lake: a version a text, one draft for
//! one question, the limits, and what becomes of a draft that a person
//! registers.

use tumult_lake::{
    KeptDraft, NewDraft, Refusal, RegisteredDefinition, Store, StoreError, DRAFT_WINDOW_NS,
    MAX_DRAFTS, MAX_DRAFT_BYTES,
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
fn the_same_text_is_one_version_and_another_text_is_the_next() {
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
    assert_eq!(keep("title: a", NOW + 3), kept(1, false));

    let versions = store
        .read_only()
        .unwrap()
        .draft_versions("draft-1")
        .unwrap();
    let texts: Vec<_> = versions
        .iter()
        .map(|v| (v.version, v.definition_toon.as_str(), v.drafted_at_ns))
        .collect();
    assert_eq!(texts, [(2, "title: b", NOW + 2), (1, "title: a", NOW)]);
    assert_ne!(versions[0].content_hash, versions[1].content_hash);
    assert_ne!(versions[0].registry_id, versions[1].registry_id);
    assert_eq!(versions[0].client.as_deref(), Some("claude-code"));
    assert_eq!(versions[0].reasons_json, r#"{"why":[]}"#);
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

#[test]
fn a_draft_is_told_apart_from_a_definition_until_a_person_registers_it() {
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
    assert_eq!(drafts.len(), 1, "{drafts:?}");
    assert_eq!(drafts[&text.id].environment, "staging");
    assert_eq!(drafts[&text.id].id, "draft-1", "the first one");
    let of_it = reader.drafts_of_definition(&text.id).unwrap();
    let ids: Vec<&str> = of_it.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["draft-1", "draft-2"]);

    writer.register_draft(&text.id).unwrap();
    let reader = store.read_only().unwrap();
    assert!(reader.draft_definitions().unwrap().is_empty());
    assert_eq!(reader.draft_versions("draft-1").unwrap().len(), 1);
}

#[test]
fn a_draft_of_a_text_that_a_person_registered_leaves_it_registered() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let mut file = definition("title: a", NOW);
    file.id = "reg-of-a-file".into();
    writer.register_definition(&file).unwrap();

    let made = writer.keep_draft(&draft("draft-1"), &definition("title: a", NOW));

    assert_eq!(made.unwrap(), kept(1, true));
    let reader = store.read_only().unwrap();
    assert!(reader.draft_definitions().unwrap().is_empty());
    let version = &reader.draft_versions("draft-1").unwrap()[0];
    assert_eq!(version.registry_id, "reg-of-a-file");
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
    // What the user has already is still found, and another user has a share
    // of their own.
    let first = definition("title: 0", NOW + 100);
    let found = writer.keep_draft(&draft("draft-1"), &first).unwrap();
    assert_eq!(found, kept(1, false));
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
