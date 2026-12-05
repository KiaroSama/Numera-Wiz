//! Behavior fixtures for the canonical MuxCls stream and metadata rules.
use super::*;
pub(super) fn unit_selection_and_tag_actions_never_discard_extra_fields() {
    for wire in [
        r#"{"mode":"all","values":[1]}"#,
        r#"{"mode":"none","unexpected":null}"#,
    ] {
        assert!(serde_json::from_str::<Selector>(wire).is_err(), "{wire}");
    }
    for wire in [
        r#"{"action":"keep","value":"changed"}"#,
        r#"{"action":"clear","unexpected":null}"#,
    ] {
        assert!(serde_json::from_str::<TagPatch>(wire).is_err(), "{wire}");
    }
    for wire in [r#"{"mode":"all"}"#, r#"{"mode":"none"}"#] {
        let value: Selector = serde_json::from_str(wire).unwrap();
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            serde_json::from_str::<serde_json::Value>(wire).unwrap()
        );
    }
}
fn stream(index: u32, kind: StreamKind, language: &str) -> Stream {
    Stream {
        index,
        kind,
        codec: "test".into(),
        tags: BTreeMap::from([("language".into(), language.into())]),
        dispositions: BTreeSet::new(),
    }
}
fn intent() -> CleanIntent {
    CleanIntent {
        audio_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::SkipFile,
        },
        subtitle_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::AllowEmpty,
        },
        audio_order: vec![],
        subtitle_order: vec![],
        stream_tag_patches: vec![],
        disposition_patches: vec![],
        metadata_patch: None,
        chapter_import: None,
        preservation: Preservation::default(),
    }
}
pub(super) fn index_zero_and_independent_attachments() {
    let source = vec![
        stream(0, StreamKind::Audio, "eng"),
        stream(1, StreamKind::Video, "und"),
        stream(2, StreamKind::Subtitle, "fas"),
        stream(3, StreamKind::Attachment, "und"),
    ];
    let mut rules = intent();
    rules.audio_selection.selector = Selector::SourceIndices { values: vec![0] };
    rules.subtitle_selection.selector = Selector::None;
    let result = resolve(&source, &rules).unwrap();
    assert_eq!(
        result.streams.iter().map(|s| s.index).collect::<Vec<_>>(),
        vec![0, 1, 3]
    );
    assert_eq!(result.action, CleanAction::Remux);

    rules.audio_selection.selector = Selector::ExcludeTypeOrdinals { values: vec![1] };
    rules.audio_selection.no_match = NoMatch::Reject;
    let shifted = vec![
        stream(7, StreamKind::Audio, "fra"),
        stream(2, StreamKind::Video, "und"),
        stream(3, StreamKind::Audio, "eng"),
        stream(5, StreamKind::Attachment, "und"),
    ];
    let result = resolve(&shifted, &rules).unwrap();
    assert_eq!(
        result.streams.iter().map(|s| s.index).collect::<Vec<_>>(),
        vec![2, 3, 5]
    );
    let missing = resolve(&source, &rules).unwrap_err();
    assert_eq!(missing.code, "NO_AUDIO_MATCH");
    rules.audio_selection.selector = Selector::ExcludeTypeOrdinals { values: vec![0] };
    let all_removed = resolve(&source, &rules).unwrap();
    assert_eq!(all_removed.action, CleanAction::Remux);
    assert!(
        !all_removed
            .streams
            .iter()
            .any(|s| s.kind == StreamKind::Audio)
    );

    let mut source = source;
    let mut cover = stream(4, StreamKind::Video, "und");
    cover
        .dispositions
        .extend(["attached_pic".into(), "default".into()]);
    source.push(cover);
    let mut strip = intent();
    strip.preservation.dispositions = false;
    let kept = resolve(&source, &strip).unwrap();
    let cover = kept.streams.last().unwrap();
    assert!(cover.attached_picture());
    assert_eq!(cover.dispositions, BTreeSet::from(["attached_pic".into()]));
    assert!(
        kept.streams[..4]
            .iter()
            .all(|stream| stream.dispositions.is_empty())
    );
    strip.preservation.attached_pictures = false;
    let removed = resolve(&source, &strip).unwrap();
    assert!(removed.streams.iter().all(|stream| stream.index != 4));
}
pub(super) fn patches_use_original_language_and_last_explicit_field() {
    let source = vec![
        stream(0, StreamKind::Video, "und"),
        stream(1, StreamKind::Audio, " ENG "),
        stream(2, StreamKind::Audio, "eng"),
    ];
    let mut rules = intent();
    rules.audio_order = vec![2, 2, 77, 1];
    rules.stream_tag_patches = vec![
        StreamTagPatch {
            kind: StreamKind::Audio,
            source_indices: vec![],
            original_languages: vec!["eng".into()],
            language: TagPatch::Set {
                value: "fas".into(),
            },
            title: TagPatch::Set {
                value: "First".into(),
            },
        },
        StreamTagPatch {
            kind: StreamKind::Audio,
            source_indices: vec![2],
            original_languages: vec![],
            language: TagPatch::Keep,
            title: TagPatch::Clear,
        },
        StreamTagPatch {
            kind: StreamKind::Audio,
            source_indices: vec![],
            original_languages: vec!["fas".into()],
            language: TagPatch::Set {
                value: "jpn".into(),
            },
            title: TagPatch::Keep,
        },
    ];
    let result = resolve(&source, &rules).unwrap();
    assert_eq!(result.streams[1].index, 2);
    assert_eq!(result.streams[1].tags["language"], "fas");
    assert!(!result.streams[1].tags.contains_key("title"));
    assert_eq!(result.streams[2].tags["title"], "First");
    assert!(result.warnings.iter().any(|v| v.contains("77")));

    let mut source = source;
    source[1].dispositions = BTreeSet::from(["default".into(), "comment".into()]);
    source[2].dispositions = BTreeSet::from(["original".into()]);
    rules.disposition_patches = vec![crate::dispositions::Patch {
        stream: 2,
        add: Vec::new(),
        remove: Vec::new(),
        clear_all: false,
        exclusive_default: true,
    }];
    let resolved = resolve(&source, &rules).unwrap();
    assert_eq!(
        resolved.streams[1].dispositions,
        BTreeSet::from(["default".into(), "original".into()])
    );
    assert_eq!(
        resolved.streams[2].dispositions,
        BTreeSet::from(["comment".into()])
    );
    rules.disposition_patches[0].remove = vec!["default".into()];
    assert_eq!(
        resolve(&source, &rules).unwrap_err().code,
        "VALIDATION_ERROR"
    );
}
pub(super) fn no_match_and_exact_language_are_explicit() {
    let source = vec![
        stream(0, StreamKind::Video, "und"),
        stream(1, StreamKind::Audio, "eng"),
    ];
    let mut rules = intent();
    rules.audio_selection.selector = Selector::Languages {
        values: vec!["en".into()],
    };
    assert_eq!(resolve(&source, &rules).unwrap().action, CleanAction::Skip);
    rules.audio_selection.selector = Selector::None;
    assert_eq!(resolve(&source, &rules).unwrap().action, CleanAction::Remux);
    rules.audio_selection.selector = Selector::Languages { values: vec![] };
    assert!(resolve(&source, &rules).is_err());
}
pub(super) fn donor_unknown_language_labels_remain_selectable() {
    let source = vec![
        stream(0, StreamKind::Video, "und"),
        stream(1, StreamKind::Audio, " *UkNoWn "),
        stream(2, StreamKind::Audio, "uknown"),
    ];
    let mut rules = intent();
    rules.audio_selection.selector = Selector::Languages {
        values: vec!["und".into()],
    };
    let result = resolve(&source, &rules).unwrap();
    assert_eq!(result.action, CleanAction::CopyUnchanged);
    assert_eq!(
        result.streams.iter().map(|s| s.index).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(result.streams[1].tags["language"], " *UkNoWn ");

    let mut source = source;
    source.push(stream(3, StreamKind::Audio, " NULL "));
    source.push(stream(4, StreamKind::Audio, "\u{1c}*UKNOWN\u{1f}"));
    source.push(stream(5, StreamKind::Audio, "eng"));
    source.push(stream(6, StreamKind::Audio, "en"));
    let selector = serde_json::json!({"mode": "exact_languages", "values": ["und", "en"]});
    rules.audio_selection.selector = serde_json::from_value(selector.clone()).unwrap();
    assert_eq!(
        serde_json::to_value(&rules.audio_selection.selector).unwrap(),
        selector
    );
    assert_eq!(
        resolve(&source, &rules)
            .unwrap()
            .streams
            .iter()
            .map(|s| s.index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 4, 6]
    );
    rules.audio_selection.selector = Selector::Languages {
        values: vec!["und".into(), "en".into()],
    };
    assert_eq!(
        resolve(&source, &rules)
            .unwrap()
            .streams
            .iter()
            .map(|s| s.index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 6]
    );
}
pub(super) fn no_op_copy_and_metadata_only_remux_are_distinct() {
    let source = vec![
        stream(0, StreamKind::Video, "und"),
        stream(1, StreamKind::Audio, "eng"),
    ];
    let mut rules = intent();
    assert_eq!(
        resolve(&source, &rules).unwrap().action,
        CleanAction::CopyUnchanged
    );
    rules.preservation.global_tags = false;
    assert_eq!(resolve(&source, &rules).unwrap().action, CleanAction::Remux);
}
