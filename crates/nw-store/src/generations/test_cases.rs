//! Verify append-only generation selection and durable store identity.
use super::*;
fn activation(root_id: &str, location: GenerationLocation) -> Activation {
    Activation {
        schema_version: 1,
        sequence: 0,
        id: uuid::Uuid::new_v4().to_string(),
        operation_id: uuid::Uuid::new_v4().to_string(),
        root_id: root_id.into(),
        generation: 1,
        store_version: 2,
        location,
        required_capabilities: vec!["receipts.v1".into()],
        previous_sha256: None,
    }
}
pub(super) fn activation_is_append_only_and_unsupported_capabilities_cannot_fall_back() {
    let temporary = tempfile::tempdir().unwrap();
    let root = security::private_directory(&temporary.path().join("data-root")).unwrap();
    let generation = security::private_directory(&root.join("state/generations/1")).unwrap();
    let store = Store::open(&generation).unwrap();
    let root_id = store.root_id().to_owned();
    drop(store);
    let lease = RootLease::acquire(&root).unwrap();
    lease
        .append_activation(activation(&root_id, GenerationLocation::LegacyOne {}))
        .unwrap();
    assert_eq!(lease.selection().unwrap().generation, 1);
    let first =
        security::read_private(&root.join("state/activations/0000000001.json"), 65536).unwrap();
    let mut second = activation(&root_id, GenerationLocation::LegacyOne {});
    second.id = uuid::Uuid::new_v4().to_string();
    let held = lease.lock_activation_mutation().unwrap();
    let (entered, started) = std::sync::mpsc::channel();
    let (done, completed) = std::sync::mpsc::channel();
    let writer = lease.clone();
    let append = std::thread::spawn(move || {
        entered.send(()).unwrap();
        done.send(writer.append_activation(second)).unwrap();
    });
    let deadline = std::time::Duration::from_secs(5);
    started.recv_timeout(deadline).unwrap();
    assert!(matches!(
        completed.recv_timeout(std::time::Duration::from_millis(40)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(!root.join("state/activations/0000000002.json").exists());
    drop(held);
    completed.recv_timeout(deadline).unwrap().unwrap();
    append.join().unwrap();
    assert_eq!(
        security::read_private(&root.join("state/activations/0000000001.json"), 65536).unwrap(),
        first
    );
    let mut unsupported = activation(&root_id, GenerationLocation::LegacyOne {});
    unsupported
        .required_capabilities
        .push("future.unsupported".into());
    assert_eq!(
        lease.append_activation(unsupported).unwrap_err().code,
        "STORE_VERSION_UNSUPPORTED"
    );
    assert_eq!(activations(&root).unwrap().len(), 2);
    owned_acl_evidence_preserves_activation_selection(&root, &lease, &generation, &root_id, &first);
}
fn owned_acl_evidence_preserves_activation_selection(
    root: &Path,
    lease: &RootLease,
    generation: &Path,
    root_id: &str,
    first: &[u8],
) {
    use std::io::Write as _;

    let directory = root.join("state/activations");
    let paths = [
        directory.join("0000000001.json"),
        directory.join("0000000002.json"),
    ];
    let bytes = paths.each_ref().map(|path| std::fs::read(path).unwrap());
    assert_eq!(bytes[0].as_slice(), first);
    let records: [Activation; 2] = bytes
        .each_ref()
        .map(|bytes| serde_json::from_slice(bytes).unwrap());
    assert_eq!(records[0].sequence, 1);
    assert_eq!(records[1].sequence, 2);
    let ids = records.each_ref().map(|record| record.id.clone());
    assert_ne!(ids[0], ids[1]);
    let assert_raw_unchanged = || {
        for (path, expected) in paths.iter().zip(&bytes) {
            assert_eq!(std::fs::read(path).unwrap(), *expected);
        }
    };
    let assert_selection_unchanged = || {
        assert_eq!(
            active_generation_path(root)
                .expect("Owned auxiliary files must preserve the active generation path"),
            generation
        );
        let selected = lease
            .selection()
            .expect("Owned auxiliary files must preserve the activation selection");
        assert_eq!(selected.generation, 1);
        assert_eq!(selected.store_version, Some(2));
        assert_eq!(selected.root_id.as_deref(), Some(root_id));
        assert_eq!(selected.activation_id.as_deref(), Some(ids[1].as_str()));
        assert_eq!(selected.location, GenerationLocation::LegacyOne {});
        assert_eq!(lease.path(&selected).unwrap(), generation);
        let history = activations(root).unwrap();
        assert_eq!(history.len(), 2);
        for ((record, hash), (id, raw)) in history.iter().zip(ids.iter().zip(&bytes)) {
            assert_eq!(&record.id, id);
            assert_eq!(record.root_id, root_id);
            assert_eq!(*hash, hex::encode(Sha256::digest(raw)));
        }
        assert_raw_unchanged();
    };
    assert_selection_unchanged();

    // Hold a real producer-named file throughout the reader's enumeration window.
    let mut evidence = tempfile::Builder::new()
        .prefix(security::ACL_EVIDENCE_PREFIX)
        .tempfile_in(&directory)
        .unwrap();
    evidence.write_all(b"Owned ACL evidence fixture").unwrap();
    assert_selection_unchanged();
    assert!(evidence.path().is_file());
    evidence.close().unwrap();
    assert_selection_unchanged();

    let unknown = tempfile::Builder::new()
        .prefix("unexpected-activation-")
        .tempfile_in(&directory)
        .unwrap();
    assert_eq!(
        active_generation_path(root).unwrap_err().code,
        "STORE_ACTIVATION_INVALID"
    );
    assert_eq!(
        lease.selection().unwrap_err().code,
        "STORE_ACTIVATION_INVALID"
    );
    assert_raw_unchanged();
    unknown.close().unwrap();
    assert_selection_unchanged();

    // Reserved auxiliary names are ignored as records but still consume the budget.
    let mut reserved = Vec::new();
    for _ in 0..MAX_DIRECTORY_ENTRIES - paths.len() {
        reserved.push(
            tempfile::Builder::new()
                .prefix(".credential-budget-")
                .tempfile_in(&directory)
                .unwrap(),
        );
    }
    assert_eq!(
        std::fs::read_dir(&directory).unwrap().count(),
        MAX_DIRECTORY_ENTRIES
    );
    assert_selection_unchanged();
    let overflow = tempfile::Builder::new()
        .prefix(".credential-budget-")
        .tempfile_in(&directory)
        .unwrap();
    assert_eq!(
        active_generation_path(root).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(lease.selection().unwrap_err().code, "RESOURCE_LIMIT");
    assert_raw_unchanged();
    overflow.close().unwrap();
    for entry in reserved {
        entry.close().unwrap();
    }
    assert_selection_unchanged();
}
pub(super) fn a_generation_switch_preserves_the_same_store_identity_key_and_receipt_kernel() {
    let temporary = tempfile::tempdir().unwrap();
    let root = security::private_directory(&temporary.path().join("data-root")).unwrap();
    let generation = security::private_directory(&root.join("state/generations/1")).unwrap();
    let store = Store::open(&generation).unwrap();
    let root_id = store.root_id().to_owned();
    store
        .put(
            "unit/preserved",
            &serde_json::json!({"value":"9007199254740993"}),
        )
        .unwrap();
    let lease = RootLease::acquire(&root).unwrap();
    store.close_generation(&lease).unwrap();
    let operation_id = uuid::Uuid::new_v4().to_string();
    let target = root
        .join("state/generation-workspaces")
        .join(&operation_id)
        .join("target");
    security::private_directory(&target).unwrap();
    std::fs::copy(generation.join("store.redb"), target.join("store.redb")).unwrap();
    let mut event = activation(
        &root_id,
        GenerationLocation::Workspace {
            operation_id,
            role: GenerationRole::Target,
        },
    );
    event.generation = 3;
    lease.append_activation(event).unwrap();
    store.attach_activated_generation(&lease).unwrap();
    assert_eq!(store.root_id(), root_id);
    assert_eq!(
        store
            .get::<serde_json::Value>("unit/preserved")
            .unwrap()
            .unwrap()["value"],
        "9007199254740993"
    );
    assert_eq!(store.generation_path().unwrap(), target);
    assert_eq!(
        RootLock::acquire(&generation).err().unwrap().code,
        "OWNER_BUSY"
    );
    assert_eq!(RootLock::acquire(&target).err().unwrap().code, "OWNER_BUSY");
    store.close_generation(&lease).unwrap();
    store.reopen_current_generation(&lease).unwrap();
    let mut observed_while_writing = false;
    let refused = lease.with_selected_generation_read(|_, _| {
        observed_while_writing = true;
        Ok(())
    });
    assert_eq!(refused.unwrap_err().code, "OWNER_BUSY");
    assert!(!observed_while_writing);
    drop(store);
    for _ in 0..2 {
        lease
            .with_selected_generation_read(|path, selected| {
                assert_eq!(path, target);
                assert_eq!(selected.generation, 3);
                assert_eq!(RootLock::acquire(path).err().unwrap().code, "OWNER_BUSY");
                assert_eq!(versions::inspect_closed(path)?.root_id, root_id);
                Ok(())
            })
            .unwrap();
    }
    // The read observer retains the same guard; normal attachment must take
    // that guard from the registry rather than acquire a duplicate lock.
    let reopened = Store::open_selected(&lease).unwrap();
    assert_eq!(
        reopened
            .get::<serde_json::Value>("unit/preserved")
            .unwrap()
            .unwrap()["value"],
        "9007199254740993"
    );
    drop(reopened);
    let mut observed_non_initialization = false;
    let refused = lease.with_selected_initialization_read(|_| {
        observed_non_initialization = true;
        Ok(())
    });
    assert_eq!(refused.unwrap_err().code, "STORE_ACTIVATION_INVALID");
    assert!(!observed_non_initialization);
    drop(lease);
    assert_foreign_selected_generation_is_unchanged(&root, &generation, &target);
    exercise_initialization_read_ownership();
}

fn assert_foreign_selected_generation_is_unchanged(root: &Path, legacy: &Path, target: &Path) {
    let foreign = root.join("foreign-fixture");
    let store = Store::open(&foreign).unwrap();
    store
        .put(
            "profile/foreign",
            &serde_json::json!({
                "id":"foreign","name":"foreign","principal":"foreign","revision":1,
                "enabled":true,"commands":[],"objects":[],"read_roots":[],"write_roots":[]
            }),
        )
        .unwrap();
    drop(store);
    let selected = target.join("store.redb");
    std::fs::copy(foreign.join("store.redb"), &selected).unwrap();
    let before = std::fs::read(&selected).unwrap();
    let lease = RootLease::acquire(root).unwrap();
    assert_eq!(
        Store::open_selected(&lease).err().unwrap().code,
        "OWNER_IDENTITY_CONFLICT"
    );
    assert_eq!(std::fs::read(&selected).unwrap(), before);
    assert_eq!(RootLock::acquire(legacy).err().unwrap().code, "OWNER_BUSY");
}

fn exercise_initialization_read_ownership() {
    use nw_domain::{
        access::{AccessProfile, ProfileMode},
        commands::Request,
        maintenance::media_lifecycle::EnablementPhase,
    };
    let temporary = tempfile::tempdir().unwrap();
    let root = security::private_directory(&temporary.path().join("initialization-root")).unwrap();
    let assets = security::private_directory(&root.join("assets")).unwrap();
    let exports = security::private_directory(&root.join("exports")).unwrap();
    let profiles = ["agent", "browser"].map(|id| {
        let discovery = id == "agent";
        AccessProfile {
            schema_version: 2,
            id: id.into(),
            name: id.into(),
            principal: uuid::Uuid::new_v4().to_string(),
            revision: 1,
            enabled: true,
            client_sessions: !discovery,
            mode: if discovery {
                ProfileMode::Discovery
            } else {
                ProfileMode::Operate
            },
            owned_object_access: !discovery,
            allowed_command_ids: if discovery {
                nw_domain::access::DISCOVERY_COMMANDS
                    .iter()
                    .map(|id| (*id).into())
                    .collect()
            } else {
                nw_domain::access::ordinary_commands()
            },
            object_grants: Vec::new(),
            read_roots: if discovery {
                Vec::new()
            } else {
                vec![files::path_text(&assets).unwrap()]
            },
            write_roots: if discovery {
                Vec::new()
            } else {
                vec![files::path_text(&exports).unwrap()]
            },
        }
    });
    let lease = RootLease::acquire(&root).unwrap();
    let store = Store::initialize_fresh_legacy_prefix(&lease, &profiles).unwrap();
    let generation = store.generation_path().unwrap();
    let original_native = files::source_object(&generation.join("store.redb")).unwrap();
    let principal = format!("owner-{}", store.root_id());
    let scope = store.issue_scope(&principal, 100).unwrap();
    let build = "ab".repeat(32);
    let plan = store
        .prepare_media_initialization(&lease, &build, || Ok(101))
        .unwrap();
    let initialization_id = plan.id.clone();
    let source_activation_id = plan.source_activation_id.clone();
    let mut request = Request::query(
        "maintenance.initialization.accept",
        serde_json::json!({"plan":plan}),
    );
    request.replay_scope = Some(scope);
    request.idempotency_key = Some("real-initialization-read-control".into());
    let accepted = store
        .accept_media_initialization(
            &lease,
            &principal,
            &request,
            &build,
            || Ok(102),
            &tokio_util::sync::CancellationToken::new(),
        )
        .unwrap();
    assert!(accepted.ok);
    assert_eq!(
        store
            .inspect_media_initialization(&initialization_id)
            .unwrap()
            .phase,
        EnablementPhase::Succeeded
    );
    drop(store);
    drop(lease);

    // Reacquisition follows the actual HOST271 path: F is selected in a
    // workspace and acquire already retains the original LegacyOne S guard.
    let lease = RootLease::acquire(&root).unwrap();
    assert_eq!(
        RootLock::acquire(&generation).err().unwrap().code,
        "OWNER_BUSY"
    );
    let mut paths = Vec::new();
    for _ in 0..2 {
        lease
            .with_selected_initialization_read(|observed| {
                assert_eq!(observed.record.id, initialization_id);
                assert_eq!(observed.source_path, generation);
                assert_eq!(
                    observed.source_selection.activation_id.as_deref(),
                    Some(source_activation_id.as_str())
                );
                assert_eq!(
                    files::source_object(&observed.source_path.join("store.redb"))?,
                    original_native
                );
                for path in [
                    observed.target_path,
                    observed.source_path,
                    observed.baseline_path,
                ] {
                    assert_eq!(RootLock::acquire(path).err().unwrap().code, "OWNER_BUSY");
                    assert_eq!(Store::open(path).err().unwrap().code, "OWNER_BUSY");
                }
                paths = [
                    observed.target_path,
                    observed.source_path,
                    observed.baseline_path,
                ]
                .map(Path::to_owned)
                .to_vec();
                Ok(())
            })
            .unwrap();
    }
    // Attachment takes all retained guards from the same registry. It must
    // neither duplicate them nor leave H/S available to an outside writer.
    let reopened = Store::open_selected(&lease).unwrap();
    for path in &paths {
        assert_eq!(RootLock::acquire(path).err().unwrap().code, "OWNER_BUSY");
    }
    assert_eq!(
        reopened
            .replay(&principal, &request, 103)
            .unwrap()
            .unwrap()
            .receipt_id,
        accepted.receipt_id
    );
    let mut observed_live = false;
    let refused = lease.with_selected_initialization_read(|_| {
        observed_live = true;
        Ok(())
    });
    assert_eq!(refused.unwrap_err().code, "OWNER_BUSY");
    assert!(!observed_live);
    drop(reopened);
    drop(lease);

    // A real hardlink alias cannot substitute S's file for independent H.
    // Preserve the genuine H object by rename and restore it afterward.
    let baseline = &paths[2];
    let retained = baseline.with_file_name("retained-baseline-alias-control");
    std::fs::rename(baseline, &retained).unwrap();
    security::private_directory(baseline).unwrap();
    std::fs::hard_link(generation.join("store.redb"), baseline.join("store.redb")).unwrap();
    let lease = RootLease::acquire(&root).unwrap();
    let mut observed_alias = false;
    let refused = lease.with_selected_initialization_read(|_| {
        observed_alias = true;
        Ok(())
    });
    assert_eq!(refused.unwrap_err().code, "STORE_ACTIVATION_INVALID");
    assert!(!observed_alias);
    drop(lease);
    std::fs::remove_dir_all(baseline).unwrap();
    std::fs::rename(&retained, baseline).unwrap();
    let lease = RootLease::acquire(&root).unwrap();
    lease
        .with_selected_initialization_read(|observed| {
            assert_eq!(observed.baseline_path, baseline);
            assert_eq!(observed.record.id, initialization_id);
            Ok(())
        })
        .unwrap();
}
pub(super) fn a_copy_with_the_same_root_uuid_but_another_replay_key_cannot_activate() {
    let temporary = tempfile::tempdir().unwrap();
    let root = security::private_directory(&temporary.path().join("data-root")).unwrap();
    let source = security::private_directory(&root.join("state/generations/1")).unwrap();
    let store = Store::open(&source).unwrap();
    let root_id = store.root_id().to_owned();
    drop(store);
    let operation_id = uuid::Uuid::new_v4().to_string();
    let target = security::private_directory(
        &root
            .join("state/generation-workspaces")
            .join(&operation_id)
            .join("target"),
    )
    .unwrap();
    std::fs::copy(source.join("store.redb"), target.join("store.redb")).unwrap();
    let changed = redb::Database::open(target.join("store.redb")).unwrap();
    let write = changed.begin_write().unwrap();
    {
        let mut table = write.open_table(crate::RECORDS).unwrap();
        table
            .insert("meta/signing-key", [7u8; 32].as_slice())
            .unwrap();
    }
    write.commit().unwrap();
    drop(changed);
    let lease = RootLease::acquire(&root).unwrap();
    let event = activation(
        &root_id,
        GenerationLocation::Workspace {
            operation_id,
            role: GenerationRole::Target,
        },
    );
    assert_eq!(
        lease.append_activation(event).unwrap_err().code,
        "OWNER_IDENTITY_CONFLICT"
    );
    assert!(activations(&root).unwrap().is_empty());
    assert_eq!(
        lease.selection().unwrap().location,
        GenerationLocation::LegacyOne {}
    );
}
