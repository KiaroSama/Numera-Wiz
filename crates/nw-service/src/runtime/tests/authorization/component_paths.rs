use super::super::super::*;

pub(in crate::runtime::tests) async fn broad_owner_authority_cannot_publish_media_into_component_namespaces()
 {
    let root = tempfile::tempdir().unwrap();
    let programs = root.path().join("programs");
    std::fs::create_dir(&programs).unwrap();
    let a = programs.join("ffmpeg");
    let b = programs.join("ffprobe");
    std::fs::write(&a, b"unexecuted path-policy fixture").unwrap();
    std::fs::write(&b, b"unexecuted path-policy fixture").unwrap();
    let service = Service::open(root.path().join("data"), Some((a, b)))
        .await
        .unwrap();
    assert_eq!(
        service
            .path(
                &service.owner(),
                &programs.join("untrusted-output.mkv"),
                true
            )
            .unwrap_err()
            .code,
        "PATH_DENIED"
    );
    assert!(
        service
            .path(
                &service.owner(),
                &std::fs::canonicalize(root.path().join("data/exports"))
                    .unwrap()
                    .join("allowed.mkv"),
                true
            )
            .is_ok()
    );
    assert!(!programs.join("untrusted-output.mkv").exists());
}
