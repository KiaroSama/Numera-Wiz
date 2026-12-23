//! Exercise retained public observations across revocation and cancellation.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum PagePath {
    Fresh,
    Cursor,
}
impl PagePath {
    fn label(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Cursor => "cursor",
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Action {
    Cancel,
    Ttl,
    Command,
    Grant,
}
impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Cancel => "cancel",
            Self::Ttl => "ttl",
            Self::Command => "command",
            Self::Grant => "grant",
        }
    }
}
fn retained(service: &Service, context: &Context) -> BTreeSet<String> {
    service
        .snapshots
        .lock()
        .unwrap()
        .entries
        .iter()
        .filter(|(_, snapshot)| snapshot.principal == context.principal)
        .map(|(id, _)| id.clone())
        .collect()
}
async fn retire(service: &Arc<Service>, context: &Context, kind: InventoryKind, id: &str) {
    let page = query(
        service,
        context,
        kind.command(),
        json!({"limit":64,"replace_snapshot":id}),
    )
    .await;
    assert!(page["next_cursor"].is_null());
    assert!(retained(service, context).is_empty());
}
#[derive(Clone, Copy)]
pub(super) struct Withdrawal<'a> {
    pub(super) job: &'a str,
    pub(super) batch: &'a str,
    pub(super) all: &'a [BTreeSet<String>; 4],
}
pub(super) struct Matrix<'a> {
    pub(super) service: &'a Arc<Service>,
    pub(super) owner_scope: &'a str,
    pub(super) context: &'a Context,
    pub(super) profile: &'a mut AccessProfile,
    pub(super) expected: &'a BTreeSet<String>,
    pub(super) withdrawal: Option<Withdrawal<'a>>,
}
impl Matrix<'_> {
    pub(super) async fn case(&mut self, kind: InventoryKind, path: PagePath, action: Action) {
        let service = self.service;
        let owner_scope = self.owner_scope;
        let context = self.context;
        let profile = &mut *self.profile;
        let expected = self.expected;
        let withdrawal = self.withdrawal;
        let label = format!("{}/{}/{}", kind.command(), path.label(), action.label());
        eprintln!("real-producers: case started {label}");
        assert!(retained(service, context).is_empty(), "{label}");
        assert!(!service.busy());
        let baseline = query(service, context, kind.command(), json!({"limit":64})).await;
        page_control(&baseline, kind, expected, 64);
        let first = query(service, context, kind.command(), json!({"limit":1})).await;
        page_control(&first, kind, expected, 1);
        let ticket = first["snapshot_id"].as_str().unwrap().to_owned();
        let cursor = first["next_cursor"].as_str().unwrap().to_owned();
        let continuation = query(
            service,
            context,
            kind.command(),
            json!({"limit":1,"cursor":cursor}),
        )
        .await;
        assert_eq!(continuation["snapshot_id"], ticket);
        assert_eq!(continuation["projection"], kind.projection());
        assert_eq!(continuation["total_count"], expected.len());
        assert_eq!(continuation["count_accuracy"], "exact");
        assert_eq!(continuation["items"].as_array().unwrap().len(), 1);
        assert!(ids(&continuation, kind).is_subset(expected));
        assert!(ids(&continuation, kind).is_disjoint(&ids(&first, kind)));
        let same_cursor = query(
            service,
            context,
            kind.command(),
            json!({"limit":1,"cursor":cursor}),
        )
        .await;
        assert_eq!(
            same_cursor, continuation,
            "{label}: stable cursor identity/content"
        );
        assert_eq!(retained(service, context), BTreeSet::from([ticket.clone()]));
        let params = match path {
            PagePath::Fresh => {
                retire(service, context, kind, &ticket).await;
                json!({"limit":1})
            }
            PagePath::Cursor => json!({"limit":1,"cursor":cursor}),
        };
        let before = retained(service, context);
        assert!(before.len() <= 1);
        let original = profile.clone();
        let mut changed = original.clone();
        match action {
            Action::Command => {
                assert!(changed.allowed_command_ids.remove(kind.command()));
            }
            Action::Grant => {
                let job = withdrawal.unwrap().job;
                let count = changed.object_grants.len();
                changed.object_grants.retain(|grant| grant.id != job);
                assert_eq!(changed.object_grants.len() + 1, count);
            }
            Action::Cancel | Action::Ttl => {}
        }
        let cancellation = CancellationToken::new();
        let (started, ready) = std::sync::mpsc::channel();
        let (resume, waiting) = std::sync::mpsc::channel();
        let phase = match path {
            PagePath::Fresh => CatalogPhase::LegacyFresh(kind),
            PagePath::Cursor => CatalogPhase::LegacyCursor(kind),
        };
        assert!(service.catalog_hook.lock().unwrap().is_none());
        *service.catalog_hook.lock().unwrap() = Some(CatalogHook {
            phase,
            started,
            waiting,
        });
        let task_service = service.clone();
        let task_context = context.clone();
        let task_cancellation = cancellation.clone();
        let dispatch = request(kind.command(), params);
        let task = tokio::spawn(async move {
            task_service
                .dispatch_cancel(task_context, dispatch, task_cancellation)
                .await
        });
        tokio::task::spawn_blocking(move || {
            ready
                .recv_timeout(Duration::from_secs(5))
                .expect("Real producer final page barrier not reached")
        })
        .await
        .unwrap();
        // Do not inspect/replace/count the cache while the request owns its mutex.
        assert!(!cancellation.is_cancelled(), "{label}");
        let expire = match action {
            Action::Cancel => {
                cancellation.cancel();
                false
            }
            Action::Ttl => true,
            Action::Command | Action::Grant => {
                *profile = update_profile(service, owner_scope, profile, &changed).await;
                false
            }
        };
        resume.send(expire).unwrap();
        let response = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("Real producer final page dispatch did not resume")
            .unwrap();
        let after = retained(service, context);
        assert!(
            !response.ok,
            "{label}: post-render publication must fail: {response:?}"
        );
        let code = if matches!(action, Action::Cancel) {
            "CANCELLED"
        } else {
            "SNAPSHOT_EXPIRED"
        };
        assert_eq!(
            response.error.as_ref().map(|error| error.code.as_str()),
            Some(code),
            "{label}: {response:?}"
        );
        assert!(response.result.is_none(), "{label}: {response:?}");
        assert!(response.receipt_id.is_none(), "{label}: {response:?}");
        if matches!(action, Action::Ttl) {
            // The reaper may have removed the actual expired cursor after unlock.
            assert!(
                after.is_subset(&before),
                "{label}: no newly retained ticket"
            );
        } else {
            assert_eq!(after, before, "{label}: no newly retained ticket");
        }
        if matches!(action, Action::Grant) {
            let Withdrawal { job, batch, all } = withdrawal.unwrap();
            for (index, inventory) in KINDS.into_iter().enumerate().skip(1) {
                let mut visible = all[index].clone();
                let removed = match inventory {
                    InventoryKind::Jobs => visible.remove(job),
                    InventoryKind::Artifacts => visible.remove(&format!("job-{job}")),
                    InventoryKind::Batches => visible.remove(batch),
                    InventoryKind::Assets | InventoryKind::Projects => unreachable!(),
                };
                assert!(removed);
                let fresh = query(service, context, inventory.command(), json!({"limit":64})).await;
                page_control(&fresh, inventory, &visible, 64);
                assert_eq!(visible.len(), if index == 3 { 1 } else { 4 });
            }
        }
        if matches!(action, Action::Command | Action::Grant) {
            *profile = update_profile(service, owner_scope, profile, &original).await;
        }
        if let Some(id) = before.iter().next() {
            retire(service, context, kind, id).await;
        }
        assert!(retained(service, context).is_empty(), "{label}");
        let restored = query(service, context, kind.command(), json!({"limit":64})).await;
        page_control(&restored, kind, expected, 64);
        eprintln!("real-producers: case completed {label}");
    }
}
