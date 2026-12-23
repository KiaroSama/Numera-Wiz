use super::{
    EffectDisposition, EffectDomain, ListInput, MAX_LIST_LIMIT, MAX_PARAMS, catalog, counts, list,
    lookup, validate_params,
};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

#[test]
fn catalog_has_exact_481_unique_entries() {
    let entries = catalog();
    assert_eq!(entries.len(), 481);

    let mut seen = HashSet::with_capacity(entries.len());
    for entry in entries {
        assert!(
            seen.insert(entry.capability_id),
            "duplicate capability_id: {}",
            entry.capability_id
        );
        assert!(
            !entry.label.is_empty(),
            "empty label for {}",
            entry.capability_id
        );
        assert!(
            !entry.category.is_empty(),
            "empty category for {}",
            entry.capability_id
        );
    }

    // Verify deterministic sorted order by capability_id.
    for pair in entries.windows(2) {
        assert!(
            pair[0].capability_id < pair[1].capability_id,
            "catalog not sorted: {} >= {}",
            pair[0].capability_id,
            pair[1].capability_id
        );
    }
}

#[test]
fn disposition_counts_match_donor_research_v7() {
    let c = counts();
    assert_eq!(c.total, 481);
    assert_eq!(c.native, 74);
    assert_eq!(c.composed, 348);
    assert_eq!(c.component, 28);
    assert_eq!(c.application, 11);
    assert_eq!(c.unsupported, 20);
    assert_eq!(c.admitted, 461);
    assert_eq!(c.admitted + c.unsupported, c.total);
    assert!(c.gpu_capable > 0);
}

#[test]
fn admitted_and_unsupported_invariants_hold() {
    for entry in catalog() {
        if entry.disposition == EffectDisposition::Unsupported {
            assert!(
                !entry.runnable,
                "unsupported entry must not be runnable: {}",
                entry.capability_id
            );
            assert!(
                !entry.gpu_capable,
                "unsupported entry must not be gpu_capable: {}",
                entry.capability_id
            );
        } else {
            assert!(
                entry.runnable,
                "admitted entry must be runnable: {}",
                entry.capability_id
            );
            assert!(
                !entry.lowering_owner.is_empty(),
                "admitted entry missing lowering_owner: {}",
                entry.capability_id
            );
            assert!(
                !entry.ffmpeg_filters.is_empty(),
                "admitted entry missing ffmpeg_filters: {}",
                entry.capability_id
            );
        }
        if entry.gpu_capable {
            assert_eq!(
                entry.domain,
                EffectDomain::Video,
                "only video entries should report gpu_capable: {}",
                entry.capability_id
            );
        }
    }
}

#[test]
fn lookup_and_list_filters_work() {
    let bc = lookup("nw.video.color.brightness_contrast").expect("brightness_contrast present");
    assert_eq!(bc.domain, EffectDomain::Video);
    assert_eq!(bc.disposition, EffectDisposition::Composed);
    assert!(bc.runnable);
    assert!(bc.gpu_capable);
    assert!(lookup("nw.does.not.exist").is_none());

    let default_page = list(&ListInput::default()).expect("default list succeeds");
    assert_eq!(default_page.total, 481);
    assert_eq!(default_page.offset, 0);
    assert_eq!(default_page.items.len(), 50);

    let paged = list(&ListInput {
        offset: Some(460),
        limit: Some(50),
        ..Default::default()
    })
    .expect("tail page succeeds");
    assert_eq!(paged.items.len(), 21);

    let unsupported = list(&ListInput {
        disposition: Some(EffectDisposition::Unsupported),
        ..Default::default()
    })
    .expect("unsupported filter succeeds");
    assert_eq!(unsupported.total, 20);
    assert!(unsupported.items.iter().all(|e| !e.runnable));

    let runnable = list(&ListInput {
        runnable_only: Some(true),
        limit: Some(100),
        ..Default::default()
    })
    .expect("runnable filter succeeds");
    assert_eq!(runnable.total, 461);

    let gpu = list(&ListInput {
        gpu_only: Some(true),
        limit: Some(100),
        ..Default::default()
    })
    .expect("gpu filter succeeds");
    assert!(gpu.total > 0);
    assert!(gpu.items.iter().all(|e| e.gpu_capable));

    let searched = list(&ListInput {
        search: Some("BRIGHTNESS".to_owned()),
        ..Default::default()
    })
    .expect("case-insensitive search succeeds");
    assert!(
        searched
            .items
            .iter()
            .any(|e| e.capability_id == "nw.video.color.brightness_contrast")
    );

    assert!(
        list(&ListInput {
            limit: Some(0),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        list(&ListInput {
            limit: Some(MAX_LIST_LIMIT + 1),
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn validate_params_rejects_invalid_and_accepts_safe() {
    let mut ok = BTreeMap::new();
    ok.insert("brightness".to_owned(), 0.25);
    ok.insert("contrast_1.ratio-v2".to_owned(), -10.0);
    assert!(validate_params(&ok).is_ok());

    let mut nan = BTreeMap::new();
    nan.insert("x".to_owned(), f64::NAN);
    assert!(validate_params(&nan).is_err());

    let mut inf = BTreeMap::new();
    inf.insert("x".to_owned(), f64::INFINITY);
    assert!(validate_params(&inf).is_err());

    let mut neg_inf = BTreeMap::new();
    neg_inf.insert("x".to_owned(), f64::NEG_INFINITY);
    assert!(validate_params(&neg_inf).is_err());

    let mut too_big = BTreeMap::new();
    too_big.insert("x".to_owned(), 10_000_000.0);
    assert!(validate_params(&too_big).is_err());

    let mut unsafe_key = BTreeMap::new();
    unsafe_key.insert("a:b;c".to_owned(), 1.0);
    assert!(validate_params(&unsafe_key).is_err());

    let mut empty_key = BTreeMap::new();
    empty_key.insert(String::new(), 1.0);
    assert!(validate_params(&empty_key).is_err());

    let mut too_many = BTreeMap::new();
    for i in 0..=MAX_PARAMS {
        too_many.insert(format!("p{i}"), 1.0);
    }
    assert!(validate_params(&too_many).is_err());
}

#[test]
fn csv_cross_check_covers_all_donor_ids() {
    let csv_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/research-pack/research_v7/donor-effects-coverage-v7.csv");
    if !csv_path.exists() {
        return;
    }
    let content = std::fs::read_to_string(&csv_path).expect("read donor CSV");
    let mut lines = content.lines();
    let header = lines.next().expect("CSV header");
    let cid_idx = header
        .split(',')
        .position(|col| col.trim() == "canonical_capability_id")
        .expect("canonical_capability_id column");

    let mut csv_ids = HashSet::new();
    for line in lines {
        let mut in_quotes = false;
        let mut col = 0;
        let mut field = String::new();
        for ch in line.chars() {
            match ch {
                '"' => in_quotes = !in_quotes,
                ',' if !in_quotes => {
                    if col == cid_idx {
                        break;
                    }
                    col += 1;
                    field.clear();
                }
                _ if col == cid_idx => field.push(ch),
                _ => {}
            }
        }
        let id = field.trim();
        if id.starts_with("nw.") {
            csv_ids.insert(id.to_owned());
        }
    }

    assert_eq!(csv_ids.len(), 481);
    for id in &csv_ids {
        assert!(
            lookup(id).is_some(),
            "missing CSV canonical_capability_id in catalog: {id}"
        );
    }
}
