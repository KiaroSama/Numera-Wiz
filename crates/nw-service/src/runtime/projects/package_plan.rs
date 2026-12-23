//! Direct whole-file collection preview. No publication or output state is created.
use super::*;
use nw_domain::{
    media::{MAX_CLIPS, MAX_RAW_BYTES, MAX_TRACKS, RenderRead},
    projects::package_plan::{
        COMMAND, ContentReview, DependencyIssue, Input, IssueReason, MAX_CONTENT_REVIEW_BYTES,
        MAX_DIRECT_ASSETS, Preview, RegisteredSource, Scope,
    },
};
use std::collections::{BTreeSet, btree_map::Entry};

struct SourceReference {
    clip_id: EntityId,
    source_binding_id: EntityId,
}
impl SourceReference {
    fn issue(&self, reason: IssueReason) -> DependencyIssue {
        DependencyIssue {
            clip_id: self.clip_id.clone(),
            source_binding_id: self.source_binding_id.clone(),
            reason,
        }
    }
}

struct CheckedAsset {
    held: HeldSource,
    streams: BTreeSet<u32>,
    references: Vec<SourceReference>,
}

#[derive(Default)]
pub(super) struct ContentBudget {
    reserved: u64,
    checked: u64,
}
impl ContentBudget {
    pub(super) fn verify(&mut self, held: &HeldSource, cancel: &CancellationToken) -> Result<()> {
        let bytes = held.stamp.byte_len()?;
        if bytes > MAX_CONTENT_REVIEW_BYTES - self.reserved {
            return Err(domain::limit("Collection content review exceeds 512 MiB"));
        }
        // Charge each admitted file before reading, even if its digest ultimately fails.
        self.reserved += bytes;
        let observed = held.stamp.identity_with_limit(cancel, bytes)?;
        self.checked += bytes;
        if observed != held.asset.identity {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered collection content differs",
            ));
        }
        Ok(())
    }
}

fn cancelled(token: &CancellationToken) -> Result<()> {
    if token.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Source collection preview cancelled",
        ));
    }
    Ok(())
}

fn issue_reason(review: bool, error: DomainError) -> Result<IssueReason> {
    if !review {
        return Err(error);
    }
    Ok(match error.code.as_str() {
        "OBJECT_NOT_FOUND" | "PATH_DENIED" | "PERMISSION_DENIED" | "FILESYSTEM_ERROR"
        | "INPUT_DENIED" => IssueReason::Unavailable,
        "SOURCE_CHANGED" => IssueReason::SourceChanged,
        "UNSUPPORTED_SEMANTIC_NODE" | "PACKAGE_SCOPE_UNAVAILABLE" => {
            IssueReason::UnsupportedDependency
        }
        "RESOURCE_LIMIT" => IssueReason::ByteBudget,
        _ => return Err(error),
    })
}

fn load_entity(
    read: &ProjectReadSnapshot,
    id: &EntityId,
    remaining: &mut usize,
) -> Result<EntityEnvelope> {
    let raw = read
        .render_raw_entity(id, *remaining)?
        .ok_or_else(DomainError::object_not_found)?;
    *remaining -= raw.len();
    let entity: EntityEnvelope = serde_json::from_str(&raw)
        .map_err(|_| DomainError::new("PROJECT_CORRUPT", "Malformed source collection record"))?;
    if entity.id != *id || entity.project_id != read.header().id {
        return Err(DomainError::new(
            "PROJECT_CORRUPT",
            "Source collection record identity differs",
        ));
    }
    entity.validate()?;
    Ok(entity)
}

type DirectBindings = (Vec<(SourceReference, SourceBinding)>, Vec<DependencyIssue>);

fn direct_bindings(
    read: &ProjectReadSnapshot,
    id: &EntityId,
    review: bool,
    cancel: &CancellationToken,
) -> Result<DirectBindings> {
    let mut remaining = MAX_RAW_BYTES;
    let sequence: Sequence = load_entity(read, id, &mut remaining)?.payload("sequence")?;
    let tracks = read.track_ids_for_render(id, sequence.track_count, MAX_TRACKS)?;
    let mut sources = Vec::new();
    let mut issues = Vec::new();
    for track_id in tracks {
        cancelled(cancel)?;
        let track: Track = load_entity(read, &track_id, &mut remaining)?.payload("track")?;
        let clips = read.direct_source_clip_ids(
            id,
            &track_id,
            &track,
            MAX_CLIPS - sources.len() - issues.len(),
        )?;
        for clip_id in clips {
            cancelled(cancel)?;
            let occurrence = load_entity(read, &clip_id, &mut remaining)?;
            let clip: Clip = occurrence.payload("clip")?;
            if clip.track_id != track_id || clip.sequence_id != *id {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Source collection clip ownership differs",
                ));
            }
            let reference = SourceReference {
                clip_id,
                source_binding_id: clip.source_id,
            };
            let source = load_entity(read, &reference.source_binding_id, &mut remaining)?;
            let indirect = review
                && (source.references.iter().any(|reference| {
                    matches!(reference.role.as_str(), "semantic_input" | "source")
                }) || occurrence
                    .references
                    .iter()
                    .any(|reference| reference.role == "semantic_input"));
            if source.kind != "source_binding" || indirect || (review && !source.known()) {
                let error = DomainError::new(
                    "PACKAGE_SCOPE_UNAVAILABLE",
                    "Collection preview supports direct source bindings only",
                );
                issues.push(reference.issue(issue_reason(review, error)?));
                continue;
            }
            let binding: SourceBinding = source.payload("source_binding")?;
            if matches!(&binding, SourceBinding::Registered { media_kind, .. } if *media_kind != track.kind)
            {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Source collection stream differs from its track",
                ));
            }
            sources.push((reference, binding));
        }
    }
    Ok((sources, issues))
}

impl Service {
    pub(in crate::runtime) fn project_package_preview(
        &self,
        context: &Context,
        request: &Request,
        input: Input,
        cancel: &CancellationToken,
    ) -> Result<Preview> {
        cancelled(cancel)?;
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Collection preview requires a project"))?;
        let policy_revision = self
            .policy(context)?
            .as_ref()
            .map(|profile| profile.revision);
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&read, input.revision)?;
        let project_id = read.header().id.clone();
        let (bindings, mut issues) =
            direct_bindings(&read, &input.sequence_id, input.verify_content, cancel)?;
        drop(read);
        let mut budget = input.verify_content.then(ContentBudget::default);
        let _capacity = if input.verify_content {
            Some(
                self.batch_preflights
                    .try_acquire()
                    .map_err(|_| domain::limit("Collection content review capacity is busy"))?,
            )
        } else {
            None
        };
        let mut assets = BTreeMap::<String, CheckedAsset>::new();
        let mut unavailable = BTreeMap::<String, IssueReason>::new();
        let mut generated_clip_count = 0;
        for (reference, binding) in bindings {
            cancelled(cancel)?;
            let SourceBinding::Registered {
                asset_id,
                content_sha256,
                probe_sha256,
                stream_index,
                media_kind,
                ..
            } = binding
            else {
                generated_clip_count += 1;
                continue;
            };
            if let Some(reason) = unavailable.get(&asset_id) {
                issues.push(reference.issue(*reason));
                continue;
            }
            if assets.len() + unavailable.len() == MAX_DIRECT_ASSETS
                && !assets.contains_key(&asset_id)
            {
                return Err(domain::limit(
                    "Collection preview exceeds 32 registered files",
                ));
            }
            let item = match assets.entry(asset_id) {
                Entry::Occupied(item) => item.into_mut(),
                Entry::Vacant(slot) => {
                    let captured = self.collection_asset(context, slot.key()).and_then(|held| {
                        if let Some(budget) = &mut budget {
                            budget.verify(&held, cancel)?;
                        }
                        Ok(held)
                    });
                    match captured {
                        Ok(held) => slot.insert(CheckedAsset {
                            held,
                            streams: BTreeSet::new(),
                            references: Vec::new(),
                        }),
                        Err(error) => {
                            let reason = issue_reason(input.verify_content, error)?;
                            unavailable.insert(slot.into_key(), reason);
                            issues.push(reference.issue(reason));
                            continue;
                        }
                    }
                }
            };
            let observed = registered_binding(&item.held.asset, stream_index);
            let mismatch = || {
                DomainError::new(
                    "SOURCE_CHANGED",
                    "Recorded collection source differs from the current registered identity",
                )
            };
            let checked = observed.and_then(|observed| {
                if matches!(observed, SourceBinding::Registered {
                    content_sha256: content, probe_sha256: probe, media_kind: kind, ..
                } if content == content_sha256 && probe == probe_sha256 && kind == media_kind)
                {
                    Ok(())
                } else {
                    Err(mismatch())
                }
            });
            if let Err(error) = checked {
                let error = if input.verify_content && error.code == "VALIDATION_ERROR" {
                    mismatch()
                } else {
                    error
                };
                issues.push(reference.issue(issue_reason(input.verify_content, error)?));
                continue;
            }
            item.streams.insert(stream_index);
            item.references.push(reference);
        }

        // Recheck identity, project revision and current authorization before exposing results.
        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&current, input.revision)?;
        let policy = self.policy(context)?;
        if policy.as_ref().map(|profile| profile.revision) != policy_revision
            || policy
                .as_ref()
                .is_some_and(|profile| !profile.allows_command(COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Collection preview policy changed",
            ));
        }
        let mut sources = Vec::with_capacity(assets.len());
        for (asset_id, item) in assets {
            cancelled(cancel)?;
            if item.streams.is_empty() {
                continue;
            }
            let current = self
                .store
                .project_fact_hash(&named("asset", &asset_id)?)
                .and_then(|hash| {
                    if hash != item.held.record_hash {
                        return Err(DomainError::new(
                            "SOURCE_CHANGED",
                            "Registered collection source changed during review",
                        ));
                    }
                    self.object(context, &item.held.asset.id, &item.held.asset.creator)?;
                    let registered = Path::new(&item.held.asset.identity.path);
                    if self.path(context, registered, false)? != registered {
                        return Err(DomainError::new(
                            "SOURCE_CHANGED",
                            "Registered collection path changed during review",
                        ));
                    }
                    item.held.stamp.revalidate()
                });
            if let Err(error) = current {
                let reason = issue_reason(input.verify_content, error)?;
                issues.extend(
                    item.references
                        .iter()
                        .map(|reference| reference.issue(reason)),
                );
                continue;
            }
            sources.push(RegisteredSource {
                asset_id,
                registered_bytes: item.held.asset.identity.bytes.clone(),
                registered_sha256: item.held.asset.identity.sha256.clone(),
                referenced_streams: item.streams.into_iter().collect(),
            });
        }
        cancelled(cancel)?;
        Ok(Preview {
            project_id,
            sequence_id: input.sequence_id,
            revision: input.revision,
            scope: Scope::DirectRegisteredWholeFiles,
            sources,
            generated_clip_count,
            content_review: budget.map(|budget| ContentReview {
                checked_bytes: budget.checked.to_string(),
                issues,
            }),
        })
    }

    fn collection_asset(&self, context: &Context, id: &str) -> Result<HeldSource> {
        let (asset, record_hash) = self
            .store
            .registered_asset_record(&named("asset", id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let registered = Path::new(&asset.identity.path);
        let admitted = self.path(context, registered, false)?;
        if admitted != registered {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered collection path differs",
            ));
        }
        let stamp = files::SourceStamp::capture_resolved(&admitted)?;
        check_held_collection_asset(asset, record_hash, stamp)
    }
}

pub(super) fn check_held_collection_asset(
    asset: Asset,
    record_hash: String,
    stamp: files::SourceStamp,
) -> Result<HeldSource> {
    if let Some(object) = &asset.source_object {
        stamp.require_object(object)?;
    }
    if stamp.byte_len()?.to_string() != asset.identity.bytes {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Registered collection source length differs",
        ));
    }
    Ok(HeldSource {
        asset,
        stamp,
        record_hash,
    })
}

fn check_revision(read: &ProjectReadSnapshot, expected: Revision) -> Result<()> {
    let header = read.header();
    header.writable()?;
    if header.revision != expected {
        return Err(DomainError::new(
            "STALE_REVISION",
            "Selected collection revision differs from the current project",
        ));
    }
    Ok(())
}
