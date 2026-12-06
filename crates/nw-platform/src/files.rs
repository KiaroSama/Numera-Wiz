//! Filesystem contracts for reviewed sources, output directories and verified copying.
use nw_domain::{DomainError, Result};
use std::path::Path;

mod copy;
mod directory;
mod native;
#[cfg(all(windows, target_arch = "x86_64"))]
mod pinned_media;
mod source;
#[cfg(windows)]
mod windows_names;

pub use copy::{
    copy_into_staging, copy_into_staging_bound, copy_into_staging_bound_held,
    copy_into_staging_observed, prepare_verified_copy, verified_copy, verified_copy_expected,
};
pub(crate) use directory::validate_output_name;
pub use directory::{
    DirectoryStamp, RootLock, output_candidate, output_path, private_root, revalidate_output,
};
pub(crate) use native::native_object;
/// Identify the existing held native file, including a privately opened snapshot.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn held_file_object(file: &std::fs::File) -> Result<nw_domain::records::NativeObjectIdentity> {
    native_object(file)
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub use pinned_media::{PinnedCaptionPaths, PinnedMediaSource};
pub use source::{
    SourceStamp, identity, open_regular_read, revalidate, revalidate_source_object, same_object,
    source_object, source_path,
};

#[cfg(test)]
use directory::windows_output_name;
#[cfg(test)]
use native::open_regular_handle;
#[cfg(test)]
use sha2::{Digest, Sha256};
#[cfg(all(test, unix))]
use std::io::{Read, Seek, SeekFrom};
#[cfg(test)]
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
};
#[cfg(test)]
use tokio_util::sync::CancellationToken;

pub fn io_error(error: impl std::fmt::Display) -> DomainError {
    DomainError::new("FILESYSTEM_ERROR", error.to_string())
}
// Operation names are fixed at call sites; paths and error text must stay out of diagnostics.
pub(crate) fn diagnostic_io_error(operation: &'static str, error: std::io::Error) -> DomainError {
    let os_error = error.raw_os_error();
    tracing::error!(
        operation,
        os_error_present = os_error.is_some(),
        os_error,
        "Filesystem operation failed"
    );
    io_error(error)
}
pub fn path_text(path: &Path) -> Result<String> {
    path.to_str().map(String::from).ok_or_else(|| {
        DomainError::new(
            "NATIVE_PATH_UNAVAILABLE",
            "This development adapter cannot represent non-UTF-8 paths",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observed_copy_measures_each_full_pass_without_publishing_early() {
        use nw_domain::execution::{DeadlinePolicy, ProgressStage};
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        let mut file = File::create(&source).unwrap();
        let block = vec![37; 1024 * 1024];
        for _ in 0..9 {
            file.write_all(&block).unwrap();
        }
        file.sync_all().unwrap();
        drop(file);
        let cancel = CancellationToken::new();
        let expected = identity(&source, &cancel).unwrap();
        let object = source_object(&source).unwrap();
        let staging = tempfile::NamedTempFile::new_in(root.path()).unwrap();
        let path = staging.path().to_owned();
        let mut events = Vec::new();
        let (staging, actual, _source) = copy_into_staging_observed(
            &expected,
            &object,
            staging,
            &cancel,
            DeadlinePolicy::Finite { seconds: 120 },
            &mut |event| {
                events.push(event);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(actual.bytes, expected.bytes);
        assert_eq!(actual.sha256, expected.sha256);
        for stage in [
            ProgressStage::CopyBytes,
            ProgressStage::VerifyStagingBytes,
            ProgressStage::VerifySourceBytes,
        ] {
            let last = events.iter().rfind(|event| event.stage == stage).unwrap();
            assert_eq!(last.completed_bytes, expected.bytes);
            assert_eq!(last.total_bytes, expected.bytes);
        }
        assert!(!root.path().join("published.bin").exists());
        drop(staging);
        assert!(!path.exists());
    }
    #[test]
    fn observed_copy_drains_the_current_boundary_before_timeout_or_cancellation() {
        use nw_domain::execution::DeadlinePolicy;
        for timeout in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("source.bin");
            fs::write(&source, b"bounded copy fixture").unwrap();
            let cancel = CancellationToken::new();
            let expected = identity(&source, &cancel).unwrap();
            let object = source_object(&source).unwrap();
            let staging = tempfile::NamedTempFile::new_in(root.path()).unwrap();
            let path = staging.path().to_owned();
            let mut delayed = false;
            let result = copy_into_staging_observed(
                &expected,
                &object,
                staging,
                &cancel,
                DeadlinePolicy::Finite { seconds: 1 },
                &mut |_| {
                    if !delayed {
                        delayed = true;
                        if timeout {
                            std::thread::sleep(std::time::Duration::from_millis(1100));
                        } else {
                            cancel.cancel();
                        }
                    }
                    Ok(())
                },
            );
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("Interrupted copy must not succeed"),
            };
            assert_eq!(
                error.code,
                if timeout { "COPY_TIMEOUT" } else { "CANCELLED" }
            );
            assert!(!path.exists());
            assert_eq!(fs::read(&source).unwrap(), b"bounded copy fixture");
        }
    }
    #[test]
    fn windows_output_names_reject_devices_streams_and_silently_trimmed_aliases() {
        for name in [
            "NUL.mkv",
            "con .mkv",
            "COM1.mkv",
            "LPT9",
            "COM\u{b9}.mkv",
            "output.mkv:secret",
            "output.mkv.",
            "output.mkv ",
            "out\nput.mkv",
        ] {
            assert_eq!(windows_output_name(name).unwrap_err().code, "PATH_DENIED");
        }
        for name in ["résumé.mkv", ".output.mkv", "composition.mkv", "COM10.mkv"] {
            windows_output_name(name).unwrap();
        }
        #[cfg(windows)]
        super::windows_names::verify_batch_output_aliases();
    }
    #[test]
    fn reviewed_directory_identity_rejects_replacement_after_its_handle_closes() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("exports");
        fs::create_dir(&parent).unwrap();
        let parent = fs::canonicalize(parent).unwrap();
        let stamp = DirectoryStamp::capture_resolved(&parent).unwrap();
        let original = stamp.object_identity().unwrap();
        drop(stamp);
        fs::rename(&parent, parent.with_file_name("original-exports")).unwrap();
        fs::create_dir(&parent).unwrap();
        let replacement = DirectoryStamp::capture_resolved(&parent).unwrap();
        assert_eq!(
            replacement.require_object(&original).unwrap_err().code,
            "TARGET_CHANGED"
        );
    }
    #[cfg(unix)]
    #[test]
    fn held_directory_detects_replacement_without_relying_on_child_metadata() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("exports");
        fs::create_dir(&parent).unwrap();
        let parent = fs::canonicalize(parent).unwrap();
        let stamp = DirectoryStamp::capture_resolved(&parent).unwrap();
        fs::write(parent.join("source.bin"), b"reviewed source bytes").unwrap();
        let source = stamp
            .open_child_source(std::ffi::OsStr::new("source.bin"))
            .unwrap();
        let mut held_reader = source.try_clone_file().unwrap();
        fs::rename(&parent, parent.with_file_name("retained-exports")).unwrap();
        fs::create_dir(&parent).unwrap();
        assert_eq!(stamp.revalidate().unwrap_err().code, "TARGET_CHANGED");
        fs::write(parent.join("unreviewed.mkv"), b"not enumerated").unwrap();
        let mut visited = 0;
        assert_eq!(
            stamp
                .for_each_entry(|_| {
                    visited += 1;
                    Ok(())
                })
                .unwrap_err()
                .code,
            "TARGET_CHANGED"
        );
        assert_eq!(visited, 0);
        let outside = root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("source.bin"), b"private outside bytes").unwrap();
        fs::remove_file(parent.join("unreviewed.mkv")).unwrap();
        fs::remove_dir(&parent).unwrap();
        std::os::unix::fs::symlink(&outside, &parent).unwrap();
        assert_eq!(
            stamp
                .open_child_source(std::ffi::OsStr::new("source.bin"))
                .err()
                .unwrap()
                .code,
            "TARGET_CHANGED"
        );
        assert_eq!(
            source
                .identity_with_limit(&CancellationToken::new(), 1024)
                .unwrap_err()
                .code,
            "SOURCE_CHANGED"
        );
        assert!(open_regular_read(&parent.join("source.bin")).is_err());
        held_reader.seek(SeekFrom::Start(0)).unwrap();
        let mut bytes = Vec::new();
        held_reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"reviewed source bytes");
    }
    #[cfg(windows)]
    #[test]
    fn held_windows_directory_excludes_namespace_delete_until_its_lease_ends() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("exports");
        fs::create_dir(&parent).unwrap();
        let parent = fs::canonicalize(parent).unwrap();
        let stamp = DirectoryStamp::capture_resolved(&parent).unwrap();
        let moved = parent.with_file_name("retained-exports");
        assert!(fs::rename(&parent, &moved).is_err());
        stamp.revalidate().unwrap();
        drop(stamp);
        fs::rename(&parent, &moved).unwrap();
    }
    #[test]
    fn changing_directory_children_keeps_the_reviewed_parent_identity() {
        let root = tempfile::tempdir().unwrap();
        let parent = fs::canonicalize(root.path()).unwrap();
        let stamp = DirectoryStamp::capture_resolved(&parent).unwrap();
        let original = stamp.object_identity().unwrap();
        fs::write(parent.join("another-output.mkv"), b"independent child").unwrap();
        stamp.require_object(&original).unwrap();
        let mut names = Vec::new();
        stamp
            .for_each_entry(|path| {
                names.push(path.file_name().unwrap().to_owned());
                Ok(())
            })
            .unwrap();
        assert_eq!(names, vec![std::ffi::OsString::from("another-output.mkv")]);
        assert_eq!(
            stamp
                .for_each_entry(|_| Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Bounded visitor stopped"
                )))
                .unwrap_err()
                .code,
            "RESOURCE_LIMIT"
        );
        fs::remove_file(parent.join("another-output.mkv")).unwrap();
        stamp.require_object(&original).unwrap();
        stamp
            .for_each_entry(|_| {
                panic!("Removed children must not reappear through a shared stream position")
            })
            .unwrap();
        fs::create_dir(parent.join("nested")).unwrap();
        let nested = stamp
            .child_directory(std::ffi::OsStr::new("nested"))
            .unwrap();
        let source_name = std::ffi::OsStr::new("source.bin");
        assert!(!nested.child_entry_exists(source_name).unwrap());
        fs::write(parent.join("nested/source.bin"), b"held child").unwrap();
        assert!(nested.child_entry_exists(source_name).unwrap());
        let child = nested
            .open_child_source(std::ffi::OsStr::new("source.bin"))
            .unwrap();
        assert_eq!(
            child
                .identity_with_limit(&CancellationToken::new(), 10)
                .unwrap()
                .sha256,
            hex::encode(Sha256::digest(b"held child"))
        );
        assert!(
            nested
                .open_child_source(std::ffi::OsStr::new("../source.bin"))
                .is_err()
        );
    }
    #[test]
    fn original_object_survives_handle_drop_but_rejects_identical_replacement() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        let retained = root.path().join("original.bin");
        std::fs::write(&source, b"original identity bytes").unwrap();
        let canonical = source_path(&source).unwrap();
        let identity = identity(&canonical, &CancellationToken::new()).unwrap();
        let original = source_object(&canonical).unwrap();
        revalidate_source_object(&canonical, &original).unwrap();
        std::fs::rename(&canonical, &retained).unwrap();
        std::fs::copy(&retained, &canonical).unwrap();
        revalidate(&identity, &CancellationToken::new()).unwrap();
        assert_ne!(source_object(&canonical).unwrap(), original);
        assert_eq!(
            revalidate_source_object(&canonical, &original)
                .unwrap_err()
                .code,
            "SOURCE_CHANGED"
        );
        assert_eq!(source_object(&retained).unwrap(), original);
    }
    #[test]
    fn native_object_identity_is_shared_by_hard_links_without_granting_a_path() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        let alias = root.path().join("alias.bin");
        std::fs::write(&source, b"same physical object").unwrap();
        std::fs::hard_link(&source, &alias).unwrap();
        assert_eq!(
            source_object(&source).unwrap(),
            source_object(&alias).unwrap()
        );
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn opened_input_rejects_fifo_without_waiting_for_a_writer() {
        let root = tempfile::tempdir().unwrap();
        let source = fs::canonicalize(root.path()).unwrap().join("input");
        let fixture_tool = [Path::new("/usr/bin/mkfifo"), Path::new("/bin/mkfifo")]
            .into_iter()
            .find(|path| path.is_file())
            .expect("Hosted POSIX FIFO fixture tool");
        crate::process::run(
            fixture_tool,
            &[path_text(&source).unwrap()],
            std::time::Duration::from_secs(5),
            1024,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let started = std::time::Instant::now();
        assert!(matches!(open_regular_handle(&source), Err(error) if error.code == "INPUT_DENIED"));
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }
    #[cfg(unix)]
    #[test]
    fn opened_input_does_not_follow_a_replaced_final_symlink() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("input");
        let original = root.path().join("original");
        std::fs::write(&original, b"held").unwrap();
        std::os::unix::fs::symlink(&original, &source).unwrap();
        assert!(open_regular_handle(&source).is_err());
    }
    #[test]
    fn opened_input_rejects_a_directory() {
        let root = tempfile::tempdir().unwrap();
        assert!(open_regular_handle(root.path()).is_err());
    }
    #[test]
    fn source_acceptance_stamp_rejects_replacement_even_when_bytes_are_identical() {
        #[cfg(all(windows, target_arch = "x86_64"))]
        super::pinned_media::exercise_sharing();
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        fs::write(
            &source,
            b"Identical content does not prove the same physical source",
        )
        .unwrap();
        let canonical = source_path(&source).unwrap();
        let stamp = SourceStamp::capture_resolved(&canonical).unwrap();
        stamp.revalidate().unwrap();
        let cancel = CancellationToken::new();
        let expected = identity(&canonical, &cancel).unwrap();
        let bytes = expected.bytes.parse::<u64>().unwrap();
        assert_eq!(stamp.byte_len().unwrap(), bytes);
        assert_eq!(stamp.identity_with_limit(&cancel, bytes).unwrap(), expected);
        assert_eq!(
            stamp
                .identity_with_limit(&cancel, bytes - 1)
                .unwrap_err()
                .code,
            "RESOURCE_LIMIT"
        );
        revalidate(&expected, &cancel).unwrap();
        fs::rename(&source, root.path().join("retained-original.bin")).unwrap();
        fs::write(
            &source,
            b"Identical content does not prove the same physical source",
        )
        .unwrap();
        assert_eq!(stamp.revalidate().unwrap_err().code, "SOURCE_CHANGED");
        let stamp = SourceStamp::capture_resolved(&canonical).unwrap();
        fs::write(&source, b"changed length").unwrap();
        assert_eq!(stamp.revalidate().unwrap_err().code, "SOURCE_CHANGED");
        assert_eq!(stamp.byte_len().unwrap_err().code, "SOURCE_CHANGED");
        // The bound applies again to a later identity pass, before it hashes replacement bytes.
        fs::write(&source, vec![0; bytes as usize + 1]).unwrap();
        assert_eq!(
            revalidate(&expected, &cancel).unwrap_err().code,
            "SOURCE_CHANGED"
        );

        let in_place = canonical.with_file_name("timestamp-preserved.bin");
        fs::write(&in_place, b"before").unwrap();
        let modified = fs::metadata(&in_place).unwrap().modified().unwrap();
        let stamp = SourceStamp::capture_resolved(&in_place).unwrap();
        let object = stamp.object_identity().unwrap();
        // Cross a full second so even a coarse change-time clock observes this write.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let mut writer = OpenOptions::new().write(true).open(&in_place).unwrap();
        writer.write_all(b"after!").unwrap();
        writer
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        drop(writer);
        assert_eq!(
            fs::metadata(&in_place).unwrap().modified().unwrap(),
            modified
        );
        assert_eq!(fs::read(&in_place).unwrap(), b"after!");
        assert_eq!(source_object(&in_place).unwrap(), object);
        assert_eq!(stamp.revalidate().unwrap_err().code, "SOURCE_CHANGED");
    }
    #[test]
    fn a_preopened_original_cannot_be_bound_to_a_replacement_at_its_old_path() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source.bin");
        fs::write(&path, b"same bytes, distinct physical files").unwrap();
        let canonical = source_path(&path).unwrap();
        let original = File::open(&canonical).unwrap();
        fs::rename(&canonical, root.path().join("retained.bin")).unwrap();
        fs::write(&canonical, b"same bytes, distinct physical files").unwrap();
        assert!(
            matches!(SourceStamp::capture_open_resolved(&canonical, original), Err(error) if error.code == "SOURCE_CHANGED")
        );
    }
    #[test]
    fn reviewed_copy_rejects_replacement_before_copy_and_publishes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        let output = root.path().join("output.bin");
        let cancel = CancellationToken::new();
        fs::write(&source, b"reviewed").unwrap();
        let expected = identity(&source, &cancel).unwrap();
        fs::write(&source, b"replaced").unwrap();
        assert!(verified_copy_expected(&expected, &output, &cancel).is_err());
        assert!(!output.exists());
        fs::write(&source, b"longer than the reviewed length").unwrap();
        assert_eq!(
            verified_copy_expected(&expected, &output, &cancel)
                .unwrap_err()
                .code,
            "SOURCE_CHANGED"
        );
        assert!(!output.exists());
    }
    #[test]
    fn copy_verifies_new_bytes_and_preserves_existing_destination() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        let output = root.path().join("output.bin");
        fs::write(&source, b"new media bytes").unwrap();
        let cancel = CancellationToken::new();
        let artifact = verified_copy(&source, &output, &cancel).unwrap();
        assert_eq!(artifact.bytes, "15");
        assert_eq!(fs::read(&output).unwrap(), b"new media bytes");
        fs::write(&source, b"different bytes").unwrap();
        assert!(verified_copy(&source, &output, &cancel).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"new media bytes");
    }
    #[test]
    fn cancellation_cannot_report_a_preexisting_file_as_output() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.bin");
        let output = root.path().join("output.bin");
        fs::write(&source, b"source").unwrap();
        fs::write(&output, b"old").unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(verified_copy(&source, &output, &cancel).is_err());
        assert_eq!(fs::read(output).unwrap(), b"old");
    }
    #[test]
    fn changed_output_parent_alias_is_rejected_without_creating_any_artifact() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("reviewed");
        let outside = root.path().join("outside");
        fs::create_dir(&original).unwrap();
        fs::create_dir(&outside).unwrap();
        let expected = path_text(&output_path(&original.join("result.mkv")).unwrap()).unwrap();
        fs::rename(&original, root.path().join("moved")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &original).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&outside, &original)
            .expect("Create the hosted Windows directory-symlink fixture");

        assert_eq!(
            revalidate_output(&expected).unwrap_err().code,
            "TARGET_CHANGED"
        );
        assert!(!outside.join("result.mkv").exists());
        assert!(!root.path().join("moved/result.mkv").exists());
    }
}
