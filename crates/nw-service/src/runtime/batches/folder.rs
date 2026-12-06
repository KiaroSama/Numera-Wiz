//! Private filesystem and source admission for composed folder batches.
use super::*;

struct FolderTargets {
    source: files::DirectoryStamp,
    output: files::DirectoryStamp,
    items: Vec<ItemInput>,
    excluded: Vec<FolderBatchExclusion>,
    companions: BTreeMap<String, CompanionAsset>,
}

#[derive(Default)]
struct FolderTargetPolicy<'a> {
    extension: Option<&'a str>,
    layout: FolderOutputLayout,
    overwrite: nw_domain::plans::CollisionPolicy,
    copy_companions: bool,
}

fn contains_directory(
    ancestor: &files::DirectoryStamp,
    descendant: &files::DirectoryStamp,
) -> Result<bool> {
    if descendant.path().starts_with(ancestor.path()) {
        return Ok(true);
    }
    let identity = ancestor.object_identity()?;
    if descendant.object_identity()? == identity {
        return Ok(true);
    }
    for parent in descendant.path().ancestors().skip(1) {
        if parent.is_absolute()
            && files::DirectoryStamp::capture_resolved(parent)?.object_identity()? == identity
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn folder_output_name(index: u32, source: &Path) -> Result<String> {
    let invalid = || {
        DomainError::new(
            "INVALID_RECORD",
            "Registered folder media needs a representable filename and container extension",
        )
    };
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or_else(invalid)?;
    let extension = source
        .extension()
        .and_then(|name| name.to_str())
        .filter(|name| {
            (1..=4).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .ok_or_else(invalid)?;
    let safe_stem: String = stem
        .chars()
        .take(64)
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect();
    Ok(format!(
        "media-{:02}-{safe_stem}.{}",
        index + 1,
        extension.to_ascii_lowercase()
    ))
}

pub(super) fn validate_folder_destination(
    output: &files::DirectoryStamp,
    item: &ItemInput,
    plan: &Plan,
) -> Result<()> {
    let rights = nw_domain::plans::validate_requirements(plan)?;
    let parent_identity = rights.output_create.parent_object.as_ref().ok_or_else(|| {
        DomainError::new(
            "INVALID_PLAN",
            "Folder batch child has no reviewed output parent",
        )
    })?;
    let destination = Path::new(&item.output);
    if plan.output != item.output || !destination.starts_with(output.path()) {
        return Err(DomainError::new(
            "TARGET_CHANGED",
            "Folder batch child resolved outside its derived destination",
        ));
    }
    let parent = destination.parent().ok_or_else(|| {
        DomainError::new("INVALID_PLAN", "Folder batch child has no output directory")
    })?;
    if parent == output.path() {
        output.require_object(parent_identity)?;
    } else {
        files::DirectoryStamp::capture_resolved(parent)?.require_object(parent_identity)?;
        output.revalidate()?;
    }
    Ok(())
}

fn available_folder_name(
    target: PathBuf,
    original: &BTreeSet<PathBuf>,
    selected: &mut BTreeSet<PathBuf>,
) -> Result<PathBuf> {
    let stem = target.file_stem().and_then(|name| name.to_str());
    let Some(stem) = stem else {
        return Err(DomainError::new(
            "INVALID_RECORD",
            "Folder output needs a representable filename",
        ));
    };
    let extension = target
        .extension()
        .and_then(|name| name.to_str())
        .map_or_else(String::new, |name| format!(".{name}"));
    for number in 1..=128 {
        let candidate = if number == 1 {
            target.clone()
        } else {
            target.with_file_name(format!("{stem} ({number}){extension}"))
        };
        if selected.contains(&candidate) || number > 1 && original.contains(&candidate) {
            continue;
        }
        match std::fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                selected.insert(candidate.clone());
                return Ok(candidate);
            }
            Err(error) => return Err(files::io_error(error)),
        }
    }
    Err(DomainError::new(
        "OUTPUT_EXISTS",
        "No available name among the original and 127 numbered folder outputs",
    ))
}

fn captured_companion(
    snapshot: &FolderSnapshot,
    entry: &FolderEntry,
    path: &Path,
) -> Result<CompanionAsset> {
    let invalid = || DomainError::new("INVALID_RECORD", "Incomplete retained companion identity");
    let identity = entry.identity.as_ref().ok_or_else(invalid)?;
    if Path::new(&identity.path) != path {
        return Err(invalid());
    }
    Ok(CompanionAsset {
        source: FolderCompanionSource {
            snapshot_id: snapshot.id.clone(),
            index: entry.index,
            snapshot_creator: Some(snapshot.creator.clone()),
        },
        asset: Asset {
            source_object: Some(entry.source_object.clone().ok_or_else(invalid)?),
            display_name: path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(invalid)?
                .into(),
            id: format!("companion-{}-{}", snapshot.id, entry.index),
            creator: snapshot.creator.clone(),
            identity: identity.clone(),
            probe: nw_domain::records::MediaProbe {
                probe_timeout: None,
                streams: Vec::new(),
                stream_details: BTreeMap::new(),
                format: FOLDER_COMPANION_FORMAT.into(),
                container_duration: None,
                global_tags: BTreeMap::new(),
                chapters: Value::Null,
                verification_scope: "retained_folder_bytes".into(),
            },
        },
    })
}

impl Service {
    pub(in crate::runtime) fn prepare_folder_batch(
        &self,
        context: &Context,
        input: CleanFolderBatchInput,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<FolderBatchReview> {
        input.validate()?;
        let revision = self
            .policy(context)?
            .as_ref()
            .map_or(0, |policy| policy.revision);
        self.batch_child_command(context, "assets.folder_inspect")?;
        self.batch_child_command(context, "streams.clean")?;
        let snapshot = self.read_folder(context, &input.snapshot_id)?;
        if snapshot.hash != input.snapshot_hash {
            return Err(DomainError::new(
                "FOLDER_SNAPSHOT_MISMATCH",
                "Folder snapshot hash differs from the retained intake",
            ));
        }
        if !snapshot.complete {
            return Err(DomainError::new(
                "FOLDER_INTAKE_INCOMPLETE",
                "Folder enumeration was incomplete; inspect and rescan before review",
            ));
        }
        if input.copy_companions
            && snapshot.input.companion_policy != CompanionIntakePolicy::Inventory
        {
            return Err(DomainError::new(
                "COMPANION_INVENTORY_REQUIRED",
                "Register the input folder with companion inventory before reviewing a companion copy",
            ));
        }
        let intake_failures = FolderIntakeFailures::from_snapshot(&snapshot)?;
        let failed = intake_failures
            .as_ref()
            .map_or(0, |intake| intake.failures.len());
        if failed != 0 && input.failure_policy == FailurePolicy::RejectAll {
            return Err(DomainError::new(
                "FOLDER_INTAKE_FAILED",
                format!(
                    "Folder intake retained {failed} failed entries; inspect and resolve them before review"
                ),
            ));
        }
        if !snapshot
            .entries
            .iter()
            .any(|entry| entry.outcome == FolderEntryOutcome::Registered)
        {
            return Err(DomainError::new(
                "FOLDER_EMPTY",
                "Folder intake retained no eligible registered video for cleanup",
            ));
        }
        let _preflight = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new(
                    "RESOURCE_LIMIT",
                    "Folder intake and batch preflight capacity is full",
                )
            })?;
        let FolderTargets {
            source,
            output,
            items,
            excluded,
            companions,
        } = self.folder_targets(
            context,
            &snapshot,
            &input.output_root,
            FolderTargetPolicy {
                layout: input.output_layout,
                overwrite: input.overwrite,
                copy_companions: input.copy_companions,
                ..Default::default()
            },
            cancel,
        )?;
        let plan = self.prepare_cleanup_batch(
            context,
            CleanBatchInput {
                overwrite: input.overwrite,
                items,
                intent: input.intent,
                file_times: input.file_times,
                execution_limits: input.execution_limits,
                failure_policy: input.failure_policy,
                unresolved_policy: input.unresolved_policy,
            },
            now,
            cancel,
            Some(CleanupFolderContext {
                source: &source,
                output: &output,
                policy_revision: revision,
                companions: &companions,
                intake_failures,
            }),
        )?;
        let plan = self.batch_review(context, &plan)?;
        self.confirm_batch_policy(context, revision, FOLDER_BATCH_COMMAND)?;
        Ok(FolderBatchReview {
            snapshot_id: snapshot.id,
            snapshot_hash: snapshot.hash,
            excluded,
            plan,
        })
    }

    fn folder_targets(
        &self,
        context: &Context,
        snapshot: &FolderSnapshot,
        output_root: &str,
        policy: FolderTargetPolicy<'_>,
        cancel: &CancellationToken,
    ) -> Result<FolderTargets> {
        let output = Path::new(output_root);
        let output_denied = || {
            DomainError::new(
                "PATH_DENIED",
                "Folder output requires an authorized existing ordinary absolute output directory",
            )
            .field("output_root")
        };
        if !output.is_absolute() {
            return Err(output_denied());
        }
        self.check_media_namespace(output, true)?;
        let canonical = std::fs::canonicalize(output).map_err(|_| output_denied())?;
        self.root_authority(context, &canonical, true)
            .map_err(|error| {
                if error.code == "PATH_DENIED" {
                    output_denied()
                } else {
                    error
                }
            })?;
        self.check_media_namespace(&canonical, true)?;
        if !super::folders::ordinary_metadata(output).is_ok_and(|metadata| metadata.is_dir()) {
            return Err(output_denied());
        }
        let output = files::DirectoryStamp::capture_resolved(&canonical)?;
        let source_root = Path::new(&snapshot.root);
        let source = files::DirectoryStamp::capture_resolved(source_root)?;
        source.require_object(&snapshot.root_object)?;
        if contains_directory(&source, &output)? || contains_directory(&output, &source)? {
            return Err(DomainError::new(
                "SOURCE_OUTPUT_ALIAS",
                "Folder output and intake must use disjoint directory trees",
            )
            .field("output_root"));
        }
        let mut items = Vec::new();
        let mut excluded = Vec::new();
        let mut companions = BTreeMap::new();
        let is_companion = |entry: &FolderEntry| {
            policy.copy_companions && entry.outcome == FolderEntryOutcome::CompanionInventoried
        };
        let original = if policy.layout == FolderOutputLayout::PreserveTree {
            snapshot
                .entries
                .iter()
                .filter(|entry| {
                    entry.outcome == FolderEntryOutcome::Registered || is_companion(entry)
                })
                .map(|entry| {
                    output
                        .path()
                        .join(entry.relative_path.split('/').collect::<PathBuf>())
                })
                .collect()
        } else {
            BTreeSet::new()
        };
        let mut selected = BTreeSet::new();
        for entry in &snapshot.entries {
            if cancel.is_cancelled() {
                return Err(DomainError::new(
                    "CANCELLED",
                    "Folder batch review cancelled",
                ));
            }
            let companion = is_companion(entry);
            if entry.outcome != FolderEntryOutcome::Registered && !companion {
                excluded.push(FolderBatchExclusion {
                    index: entry.index,
                    outcome: entry.outcome,
                });
                continue;
            }
            let relative = entry.relative_path.split('/').collect::<PathBuf>();
            let expected_path = source_root.join(&relative);
            self.root_authority(context, &expected_path, false)?;
            let id = if companion {
                let captured = captured_companion(snapshot, entry, &expected_path)?;
                let id = captured.asset.id.clone();
                companions.insert(id.clone(), captured);
                id
            } else {
                let id = entry.asset_id.as_deref().ok_or_else(|| {
                    DomainError::new("INVALID_RECORD", "Registered folder entry has no asset")
                })?;
                let asset: Asset = self
                    .store
                    .get(&named("asset", id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(context, id, &asset.creator)?;
                if asset.id != id
                    || asset.creator != snapshot.creator
                    || Some(&asset.identity) != entry.identity.as_ref()
                    || asset.source_object != entry.source_object
                    || Path::new(&asset.identity.path) != expected_path
                {
                    return Err(DomainError::new(
                        "INVALID_RECORD",
                        "Registered asset differs from its retained folder entry",
                    ));
                }
                id.to_owned()
            };
            let mut target = match policy.layout {
                FolderOutputLayout::Indexed => output
                    .path()
                    .join(folder_output_name(entry.index, &expected_path)?),
                FolderOutputLayout::PreserveTree => {
                    let path = output.path().join(relative);
                    let parent = path
                        .parent()
                        .filter(|parent| parent.starts_with(output.path()));
                    let Some(parent) = parent else {
                        return Err(output_denied());
                    };
                    let parent = files::DirectoryStamp::capture_resolved(parent).map_err(|_| {
                        DomainError::new(
                            "OUTPUT_DIRECTORY_UNAVAILABLE",
                            "Use an existing ordinary output subdirectory for each retained source folder",
                        )
                        .field("output_root")
                    })?;
                    if contains_directory(&source, &parent)? {
                        return Err(DomainError::new(
                            "SOURCE_OUTPUT_ALIAS",
                            "Folder output subdirectory is inside the original input tree",
                        ));
                    }
                    self.root_authority(context, parent.path(), true)?;
                    self.check_media_namespace(parent.path(), true)?;
                    if policy.overwrite.is_no_replace() {
                        available_folder_name(path, &original, &mut selected)?
                    } else {
                        path
                    }
                }
            };
            if let Some(extension) = policy.extension {
                target.set_extension(extension);
            }
            items.push(ItemInput {
                asset_id: id,
                output: files::path_text(&target)?,
            });
        }
        Ok(FolderTargets {
            source,
            output,
            items,
            excluded,
            companions,
        })
    }

    pub(in crate::runtime) fn prepare_folder_encode(
        &self,
        context: &Context,
        input: nw_domain::avc_export::FolderEncodeInput,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<FolderBatchReview> {
        use nw_domain::batches::validate_folder_reference;
        const COMMAND: &str = "media.encode_folder_plan";
        validate_folder_reference(&input.snapshot_id, &input.snapshot_hash, &input.output_root)?;
        self.batch_child_command(context, "assets.folder_inspect")?;
        self.batch_child_command(context, "media.encode")?;
        let revision = self
            .policy(context)?
            .as_ref()
            .map_or(0, |policy| policy.revision);
        let snapshot = self.read_folder(context, &input.snapshot_id)?;
        if snapshot.hash != input.snapshot_hash {
            return Err(DomainError::new(
                "FOLDER_SNAPSHOT_MISMATCH",
                "Folder snapshot hash differs from the retained intake",
            ));
        }
        if !snapshot.complete {
            return Err(DomainError::new(
                "FOLDER_INTAKE_INCOMPLETE",
                "Folder enumeration was incomplete; inspect and rescan before encode review",
            ));
        }
        let _permit = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new("RESOURCE_LIMIT", "Folder encode review capacity is full")
            })?;
        let extension = input.container.fixed_extension();
        let FolderTargets {
            source,
            output,
            items,
            excluded,
            ..
        } = self.folder_targets(
            context,
            &snapshot,
            &input.output_root,
            FolderTargetPolicy {
                extension,
                ..Default::default()
            },
            cancel,
        )?;
        if items.is_empty() {
            return Err(DomainError::new(
                "FOLDER_EMPTY",
                "Folder intake retained no eligible registered pictures",
            ));
        }
        if items.len() > nw_domain::batches::MAX_BATCH_ITEMS {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Folder encode review admits at most sixty-four registered sources",
            ));
        }
        if input.failure_policy == FailurePolicy::RejectAll
            && excluded.iter().any(|entry| {
                matches!(
                    entry.outcome,
                    FolderEntryOutcome::ProbeFailed | FolderEntryOutcome::Rejected
                )
            })
        {
            return Err(DomainError::new(
                "FOLDER_INTAKE_FAILED",
                "Review failed intake entries before a reject-all folder encode",
            ));
        }
        let items = self.review_batch_items(
            context,
            items.iter().map(|item| (item, None)),
            cancel,
            None,
            |item, _, _| {
                let plan = self.prepare_native_copy(
                    context,
                    &item.asset_id,
                    &item.output,
                    Default::default(),
                    |engine, source, path| {
                        let settings = input.settings_for(&source)?;
                        engine.avc_plan_at(source, path, settings, &context.principal, now)
                    },
                )?;
                validate_folder_destination(&output, item, &plan)?;
                Ok(plan)
            },
        )?;
        source.revalidate()?;
        output.revalidate()?;
        self.root_authority(context, source.path(), false)?;
        self.root_authority(context, output.path(), true)?;
        self.confirm_batch_policy(context, revision, COMMAND)?;
        let plan = self.retain_batch_plan(
            context,
            now,
            input.failure_policy,
            UnresolvedPolicy::Reject,
            Vec::new(),
            items,
        )?;
        Ok(FolderBatchReview {
            snapshot_id: snapshot.id,
            snapshot_hash: snapshot.hash,
            excluded,
            plan: self.batch_review(context, &plan)?,
        })
    }

    pub(in crate::runtime) fn prepare_folder_extraction(
        &self,
        context: &Context,
        input: ExtractFolderBatchInput,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<FolderBatchReview> {
        const COMMAND: &str = "streams.extract.folder_batch_plan";
        input.validate()?;
        let revision = self
            .policy(context)?
            .as_ref()
            .map_or(0, |policy| policy.revision);
        self.batch_child_command(context, "assets.folder_inspect")?;
        self.batch_child_command(context, "streams.extract")?;
        let snapshot = self.read_folder(context, &input.snapshot_id)?;
        if snapshot.hash != input.snapshot_hash {
            return Err(DomainError::new(
                "FOLDER_SNAPSHOT_MISMATCH",
                "Folder snapshot hash differs from the retained intake",
            ));
        }
        if !snapshot.complete {
            return Err(DomainError::new(
                "FOLDER_INTAKE_INCOMPLETE",
                "Folder enumeration was incomplete; inspect and rescan before review",
            ));
        }
        let _preflight = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new(
                    "RESOURCE_LIMIT",
                    "Folder extraction review capacity is full",
                )
            })?;
        let FolderTargets {
            source,
            output,
            items,
            excluded,
            ..
        } = self.folder_targets(
            context,
            &snapshot,
            &input.output_root,
            FolderTargetPolicy {
                extension: Some("mkv"),
                ..Default::default()
            },
            cancel,
        )?;
        if items.is_empty() || items.len() > nw_domain::batches::MAX_BATCH_ITEMS {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Folder extraction requires one to sixty-four registered sources",
            ));
        }
        if input.failure_policy == FailurePolicy::RejectAll
            && excluded.iter().any(|entry| {
                matches!(
                    entry.outcome,
                    FolderEntryOutcome::ProbeFailed | FolderEntryOutcome::Rejected
                )
            })
        {
            return Err(DomainError::new(
                "FOLDER_INTAKE_FAILED",
                "Review failed intake entries before a reject-all folder extraction",
            ));
        }
        let items = self.review_batch_items(
            context,
            items.iter().map(|item| (item, Some(input.selector))),
            cancel,
            None,
            |item, selector, _| {
                let plan = self.prepare_extraction(context, item, selector, now)?;
                validate_folder_destination(&output, item, &plan)?;
                Ok(plan)
            },
        )?;
        source.revalidate()?;
        output.revalidate()?;
        self.root_authority(context, source.path(), false)?;
        self.root_authority(context, output.path(), true)?;
        self.confirm_batch_policy(context, revision, COMMAND)?;
        let plan = self.retain_batch_plan(
            context,
            now,
            input.failure_policy,
            UnresolvedPolicy::PerFileNoMatch,
            Vec::new(),
            items,
        )?;
        Ok(FolderBatchReview {
            snapshot_id: snapshot.id,
            snapshot_hash: snapshot.hash,
            excluded,
            plan: self.batch_review(context, &plan)?,
        })
    }
}
