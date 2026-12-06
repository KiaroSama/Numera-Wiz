//! Seed the exact crash window after a durable rollback intent.
use super::*;

pub(super) fn seed_recorded_rollback(
    service: &Service,
    template: &Job,
    root: &Path,
    restored: bool,
) -> Case {
    let case = seed(service, template, root, false);
    let job = case.job(service);
    let target = job.plan.reviewed_output_replacement().unwrap();
    let staged = files::source_object(&case.proof).unwrap();
    fs::remove_file(&case.output).unwrap();
    fs::write(
        &case.predecessor,
        b"retained original edited before rollback",
    )
    .unwrap();
    assert_eq!(
        files::source_object(&case.predecessor).unwrap(),
        target.object
    );
    let parent = files::DirectoryStamp::capture_resolved(root).unwrap();
    let staging = files::DirectoryStamp::capture_resolved(case.proof.parent().unwrap()).unwrap();
    nw_platform::publication::confirm_reviewed_replacement_durability(&parent, &staging).unwrap();
    service
        .store
        .begin_reviewed_replacement_rollback(&case.publication, &job.plan.hash, target, &staged)
        .unwrap();
    assert_eq!(
        service
            .store
            .published(
                &job.id,
                case.publication.identity.clone(),
                case.publication.verified.clone(),
            )
            .unwrap_err()
            .code,
        "PUBLICATION_UNCONFIRMED"
    );
    assert_eq!(case.job(service).state, JobState::Publishing);
    if restored {
        fs::rename(&case.predecessor, &case.output).unwrap();
        nw_platform::publication::confirm_reviewed_replacement_durability(&parent, &staging)
            .unwrap();
    }
    assert_eq!(case.output.exists(), restored);
    assert_eq!(case.predecessor.exists(), !restored);
    case
}
