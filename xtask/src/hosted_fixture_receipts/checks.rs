//! Synthetic checks for the receipt bridge. These never emit hosted evidence.
use super::{Kind, facts::verify_signal, read_job_metadata, verify_identity};
use anyhow::{Result, ensure};
use serde_json::json;

pub(super) fn run() -> Result<()> {
    let source = "a".repeat(40);
    let digest = "b".repeat(64);
    let mut trusted = json!({
        "schema_version": 1, "source_sha": source, "run_id": "42", "attempt": 3,
        "jobs": [
            {"producer": "media-engine", "artifact_id": "6", "artifact_sha256": digest, "job_id": "1"},
            {"producer": "direct-owner", "artifact_id": "7", "artifact_sha256": digest, "job_id": "2"}
        ],
    });
    let candidate =
        json!({"schema_version":1,"source_sha":source,"rust_ci_run_id":"42","rust_ci_attempt":3});
    let metadata = read_job_metadata(&candidate, &trusted)?;
    let mut receipt = json!({
        "schema_version":1,"source_sha":source,"run_id":"42","attempt":3,
        "repository":"KiaroSama/Numera-Wiz","event":"push",
        "producer":"media-engine", "platform":"linux-x64",
        "runner_version":"ubuntu24/20261130.1","harness_sha256":digest,
        "ffmpeg_sha256":digest,"ffprobe_sha256":digest,
        "cases":{},
    });
    verify_identity(&receipt, &metadata, Kind::Media)?;
    receipt["attempt"] = json!(2);
    ensure!(
        verify_identity(&receipt, &metadata, Kind::Media).is_err(),
        "An old attempt cannot provide hosted fixture evidence"
    );
    receipt["attempt"] = json!(3);
    receipt["producer"] = json!("direct-owner");
    ensure!(
        verify_identity(&receipt, &metadata, Kind::Media).is_err(),
        "Owner facts cannot substitute for instrumented media engine facts"
    );
    receipt["producer"] = json!("media-engine");
    receipt["event"] = json!("pull_request");
    ensure!(
        verify_identity(&receipt, &metadata, Kind::Media).is_err(),
        "Review observation receipts cannot pass the protected qualification bridge"
    );

    trusted["jobs"][1]["artifact_id"] = json!("6");
    ensure!(
        read_job_metadata(&candidate, &trusted).is_err(),
        "Both producers must have distinct retained artifacts"
    );
    ensure!(
        verify_signal(&json!({"input":{},"observed":{"ok":true}})).is_err(),
        "A passing label without fixture identity or actual scope samples is inadequate"
    );
    let mut scoped = json!({
        "input": {"monitor_rgba_sha256":"9d824c15412564c0243feac6ca493cc6ecf0afc4e62c47f1573d52d06d082174",
            "width":160,"height":90,"band_widths":[53,53,54]},
        "observed": {
            "statistics_graph_sha256":"1".repeat(64),
            "statistics":{
                "y":{"min":16,"p10":16,"mean":104.40625,"p90":235,"max":235},
                "cb":{"min":102,"p10":102,"mean":119.225,"p90":128,"max":128},
                "cr":{"min":128,"p10":128,"mean":165.8,"p90":240,"max":240},
            },
            "rasters":[
                {"kind":"luma_histogram","width":256,"height":128,"graph_sha256":"2".repeat(64),
                    "rgba_sha256":digest,"pixels":{"peaks":[120,130,140],"empty":0}},
                {"kind":"luma_waveform","width":160,"height":256,"graph_sha256":"3".repeat(64),
                    "rgba_sha256":digest,"pixels":[{"peak":101,"empty":0},{"peak":102,"empty":0},{"peak":103,"empty":0}]},
                {"kind":"rgb_parade","width":240,"height":128,"graph_sha256":"4".repeat(64),
                    "rgba_sha256":digest,"pixels":[[81,82,83,0,0],[81,82,83,0,0],[81,82,83,0,0]]},
                {"kind":"chroma_vectorscope","width":192,"height":192,"graph_sha256":"5".repeat(64),
                    "rgba_sha256":digest,"pixels":{"peaks":[49,50],"empty":0}},
            ],
        },
    });
    verify_signal(&scoped)?;
    scoped["observed"]["rasters"][2]["pixels"][1][4] = json!(24);
    ensure!(
        verify_signal(&scoped).is_err(),
        "A changed instrumented pixel cannot carry a passing scope receipt"
    );
    Ok(())
}
