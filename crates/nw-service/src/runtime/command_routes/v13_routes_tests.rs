//! Tests covering all 8 new v1.3.0 session_tools donor, FFmpeg, and storage routes.
use super::*;
use nw_domain::donor_tools::{
    COMPOSITE_PLAN_COMMAND, FFMPEG_SET_PATH_COMMAND, FFMPEG_STATUS_COMMAND, QUICK_PLAN_COMMAND,
    SMART_NAME_COMMAND, SPLIT_PLAN_COMMAND, STORAGE_GET_COMMAND, STORAGE_SET_COMMAND,
};

async fn open_test_service() -> (tempfile::TempDir, Arc<Service>, Context) {
    let dir = tempfile::tempdir().expect("tempdir");
    let bins = dir.path().join("bins");
    std::fs::create_dir(&bins).expect("bins");
    let (ff, fp) = (bins.join("ffmpeg"), bins.join("ffprobe"));
    std::fs::write(&ff, b"ffmpeg-id").expect("ff");
    std::fs::write(&fp, b"ffprobe-id").expect("fp");
    let svc = Service::open(dir.path().join("data"), Some((ff, fp)))
        .await
        .expect("open");
    let owner = svc.owner();
    (dir, svc, owner)
}

#[tokio::test]
async fn v13_donor_and_platform_routes_round_trip() {
    let (dir, svc, owner) = open_test_service().await;

    let q = svc
        .dispatch(
            owner.clone(),
            Request::query(
                QUICK_PLAN_COMMAND,
                serde_json::json!({"spec": "boomerang,loop=2"}),
            ),
        )
        .await;
    assert!(q.ok, "{:?}", q.error);
    assert_eq!(q.result.unwrap()["mode"], "boomerang");

    let comp = svc
        .dispatch(
            owner.clone(),
            Request::query(
                COMPOSITE_PLAN_COMMAND,
                serde_json::json!({"mode": "pip", "corner": "tr", "audio_mix": true}),
            ),
        )
        .await;
    assert!(comp.ok, "{:?}", comp.error);
    assert!(
        comp.result.unwrap()["filter_complex"]
            .as_str()
            .unwrap()
            .contains("amix=inputs=2")
    );

    let split = svc
        .dispatch(
            owner.clone(),
            Request::query(
                SPLIT_PLAN_COMMAND,
                serde_json::json!({
                    "duration_s": 60.0,
                    "points": [15.0, 45.0],
                    "video_kbps": 4000.0,
                    "audio_kbps": 128.0
                }),
            ),
        )
        .await;
    assert!(split.ok, "{:?}", split.error);
    assert_eq!(split.result.unwrap()["part_count"], 3);

    let smart_safe = svc
        .dispatch(
            owner.clone(),
            Request::query(
                SMART_NAME_COMMAND,
                serde_json::json!({
                    "stem": "Episode:01",
                    "extension": ".mkv",
                    "audio_mode": "by_language",
                    "audio_label": "ja",
                    "sub_mode": "by_language",
                    "sub_label": "en",
                    "input_root": r"G:\Media\In",
                    "output_root": r"G:\Media\Out"
                }),
            ),
        )
        .await;
    assert!(smart_safe.ok, "{:?}", smart_safe.error);
    let smart_val = smart_safe.result.unwrap();
    assert_eq!(smart_val["folder_safe"], true);
    assert_eq!(smart_val["filename"], "Episode-01 [JA Audio + EN Subs].mkv");

    let smart_empty_ext = svc
        .dispatch(
            owner.clone(),
            Request::query(
                SMART_NAME_COMMAND,
                serde_json::json!({
                    "stem": "Clip",
                    "extension": "",
                    "audio_mode": "all",
                    "sub_mode": "none"
                }),
            ),
        )
        .await;
    assert!(smart_empty_ext.ok, "{:?}", smart_empty_ext.error);
    assert_eq!(
        smart_empty_ext.result.unwrap()["filename"],
        "Clip [All Audio + No Subs]"
    );

    let ff_status = svc
        .dispatch(
            owner.clone(),
            Request::query(FFMPEG_STATUS_COMMAND, serde_json::json!({})),
        )
        .await;
    assert!(ff_status.ok, "{:?}", ff_status.error);

    let ff_bad = svc
        .dispatch(
            owner.clone(),
            Request::query(
                FFMPEG_SET_PATH_COMMAND,
                serde_json::json!({"path": dir.path().join("missing-ffmpeg")}),
            ),
        )
        .await;
    assert!(!ff_bad.ok);
    assert_eq!(ff_bad.error.unwrap().code, "COMPONENT_UNAVAILABLE");

    let ff_pair_bad = svc
        .dispatch(
            owner.clone(),
            Request::query(
                FFMPEG_SET_PATH_COMMAND,
                serde_json::json!({
                    "ffmpeg_path": dir.path().join("missing-ffmpeg"),
                    "ffprobe_path": dir.path().join("missing-ffprobe"),
                }),
            ),
        )
        .await;
    assert!(!ff_pair_bad.ok);
    assert_eq!(ff_pair_bad.error.unwrap().code, "COMPONENT_UNAVAILABLE");

    let ff_empty = svc
        .dispatch(
            owner.clone(),
            Request::query(FFMPEG_SET_PATH_COMMAND, serde_json::json!({})),
        )
        .await;
    assert!(!ff_empty.ok);
    assert_eq!(ff_empty.error.unwrap().code, "VALIDATION_ERROR");

    let storage_get = svc
        .dispatch(
            owner.clone(),
            Request::query(STORAGE_GET_COMMAND, serde_json::json!({})),
        )
        .await;
    assert!(storage_get.ok, "{:?}", storage_get.error);

    let cache_dir = dir.path().join("custom-cache");
    let temp_dir = dir.path().join("custom-temp");
    let storage_set = svc
        .dispatch(
            owner.clone(),
            Request::query(
                STORAGE_SET_COMMAND,
                serde_json::json!({
                    "cache_dir": cache_dir,
                    "temp_dir": temp_dir,
                }),
            ),
        )
        .await;
    assert!(storage_set.ok, "{:?}", storage_set.error);
    let st_val = storage_set.result.unwrap();
    assert!(
        st_val["cache_dir"]
            .as_str()
            .unwrap()
            .contains("custom-cache")
    );
    assert!(st_val["temp_dir"].as_str().unwrap().contains("custom-temp"));
}
