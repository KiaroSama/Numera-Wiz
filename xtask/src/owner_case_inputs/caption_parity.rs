//! Protected preparatory facts for one owner-only H.264 subtitle parity case.
use super::{
    COMPACT_PRODUCT_SUMMARY, PreparedEncode, identity, packaged_nvdec, product_case, sha256,
};
use anyhow::{Context, Result, ensure};
use nw_domain::preview::nvdec::Profile;
use serde_json::{Value, json};

pub(crate) const CORPUS_FIELD: &str = "packaged_caption_parity_preparation";
pub(crate) const CUE: &[u8] = "1\n00:00:00,041 --> 00:00:00,124\nسلام دنیا\n\n".as_bytes();
pub(crate) const TICKS_MS: [i64; 6] = [0, 42, 83, 125, 167, 208];
pub(crate) const PREPARATION_SCOPE: &str = "candidate_fixed_h264_caption_cpu_input_observation";
pub(crate) const FONT_SHA256: &str =
    "7da195a74c55bef988d0d48f9508bd5d849425c1770dba5d7bfc6ce9ed848954";
const CASE: &str = "application_cpu_subtitles_nvenc_parity";
const SOURCE: &str = "h264_8bit";
pub(crate) const FILTER: &str = "@owned_subtitle_filter@";
const LUMA_BYTES: usize = 256 * 256;
const MAX_MSE_MILLI: u64 = 32_000;
const MAX_PROOF_BYTES: usize = 8 * 1024;
const CPU_REQUIRED: &[(&str, &str)] = &[
    ("-i", "fd:"),
    ("-c:v", "libx264"),
    ("-profile:v", "high"),
    ("-crf", "18"),
    ("-bf", "0"),
    ("-filter_threads", "1"),
    ("-reinit_filter:0", "0"),
    ("-drop_changed:0", "0"),
    ("-vf", FILTER),
    ("-fps_mode:v", "passthrough"),
    ("-enc_time_base:v", "1/1000"),
];

fn fields(record: &Value, expected: &[&str]) -> Result<()> {
    ensure!(
        record.as_object().is_some_and(|row| {
            row.len() == expected.len() && expected.iter().all(|key| row.contains_key(*key))
        }),
        "Caption corpus field set differs from the fixed contract"
    );
    Ok(())
}

fn cue_active(index: usize) -> bool {
    matches!(index, 1 | 2)
}

pub(crate) fn cpu_settings() -> Value {
    json!({
        "video_stream":0, "audio":{"kind":"none"}, "color":{"kind":"preserve_sdr"},
        "quality":"h264_cpu_crf18", "compute":{"mode":"cpu_only"},
    })
}

fn recipe() -> Value {
    json!({
        "command":{"id":"subtitles.burn","version":1},
        "external_subrip_sha256":sha256(CUE), "font_sha256":FONT_SHA256,
        "source_fixture":SOURCE, "ticks_ms":TICKS_MS, "format":"h264_high_bounded_matroska",
        "cpu":{"settings":cpu_settings(),"required_argv_pairs":CPU_REQUIRED},
        "nvidia":{
            "settings":{"video_stream":0, "audio":{"kind":"none"},
                "color":{"kind":"preserve_sdr"}, "quality":"h264_nvenc_cqp18",
                "compute":{"mode":"gpu_required","stages":["encode"],"profile":"h264_nvenc_cqp18"}},
            "device_selection":"verified_owner_nvidia_device",
            "retained_plan_required":true,
            "owned_caption_filter":FILTER,"upload":"nv12",
            "required_argv_pairs":[
                ["-reinit_filter:0","0"],["-drop_changed:0","0"],["-filter:v",FILTER],
                ["-i","fd:"],["-c:v","h264_nvenc"],["-profile:v","high"],["-rc","constqp"],
                ["-qp","18"],["-pix_fmt","cuda"],["-f","matroska"]
            ],
        },
        "required_flag":"-noautoscale", "separate_approval":true, "automatic_encoder_retry":false,
        "pending_checks":{"caption_geometry":true,"native_closure":true,"verified_output_identity":true,
            "same_six_original_ticks":true,"max_frame_mse_milli":MAX_MSE_MILLI},
    })
}

pub(crate) fn validate_cpu_argv(argv: &[String]) -> Result<()> {
    ensure!(
        argv.len() <= 150
            && argv.iter().all(|arg| arg.len() <= 512)
            && argv.iter().rev().take(3).map(String::as_str).eq([
                "@owned_staging@",
                "matroska",
                "-f"
            ])
            && argv
                .iter()
                .filter(|arg| arg.as_str() == "-noautoscale")
                .count()
                == 1
            && argv.iter().all(|arg| !arg.contains("nvenc")
                && !arg.contains("hwupload")
                && !matches!(
                    arg.as_str(),
                    "-hwaccel" | "-init_hw_device" | "-filter_hw_device"
                ))
            && CPU_REQUIRED.iter().all(|&(flag, value)| {
                let mut occurrences = argv.windows(2).filter(|pair| pair[0] == flag);
                occurrences.next().is_some_and(|pair| pair[1] == value)
                    && occurrences.next().is_none()
            }),
        "Reviewed CPU caption arguments differ from the explicit fixed profile"
    );
    Ok(())
}

pub(crate) fn validate_pixel_rows(rows: &Value) -> Result<()> {
    let rows = rows
        .as_array()
        .context("Missing fixed caption pixel measurements")?;
    ensure!(
        rows.len() == TICKS_MS.len(),
        "Incomplete caption pixel measurements"
    );
    for (index, row) in rows.iter().enumerate() {
        fields(
            row,
            &[
                "frame",
                "active_luma_samples",
                "matching_luma_samples",
                "mse_milli",
            ],
        )?;
        let active = row["active_luma_samples"]
            .as_u64()
            .context("Missing caption mask size")?;
        let matching = row["matching_luma_samples"]
            .as_u64()
            .context("Missing matched caption mask size")?;
        ensure!(
            row["frame"] == index
                && active <= LUMA_BYTES as u64
                && matching <= active
                && row["mse_milli"]
                    .as_u64()
                    .is_some_and(|mse| mse <= MAX_MSE_MILLI)
                && if cue_active(index) {
                    active >= 70 && matching * 10 >= active * 9
                } else {
                    active == 0
                },
            "Caption reference does not match its fixed active frames and error bounds"
        );
    }
    Ok(())
}

fn validate_record(record: &Value, document: &Value, fixtures: &Value) -> Result<()> {
    fields(
        record,
        &[
            "schema_version",
            "scope",
            "candidate_sha256",
            "application_sha256",
            "profile_sha256",
            "ffmpeg_sha256",
            "ffprobe_sha256",
            "font_sha256",
            "cue_sha256",
            "fixture_sha256",
            "decoded_source_sha256",
            "composited_sha256",
            "cpu_readback_sha256",
            "cpu_plan_sha256",
            "cpu_output_sha256",
            "cpu_output_bytes",
            "cpu_argv",
            "ticks_ms",
            "pixels",
            "owner_closure",
            "cpu_native_arguments_verified",
            "device_bound_plan_pending",
            "release_qualified",
        ],
    )?;
    ensure!(
        serde_json::to_vec(record)?.len() <= MAX_PROOF_BYTES,
        "Caption preparation is oversized"
    );
    let cpu = &document["cpu_reference"]["input"];
    let fixture = &cpu["fixture"];
    let identities = &cpu["identities"];
    ensure!(
        fixture["id"] == SOURCE,
        "Missing exact H.264 caption fixture"
    );
    packaged_nvdec::validate_fixture(Profile::H264Matroska, fixture)?;
    for key in [
        "ffmpeg_sha256",
        "ffprobe_sha256",
        "decoded_source_sha256",
        "composited_sha256",
        "cpu_readback_sha256",
        "cpu_plan_sha256",
        "cpu_output_sha256",
    ] {
        identity(record, key)?;
    }
    ensure!(
        record["schema_version"] == 1
            && record["scope"] == PREPARATION_SCOPE
            && record["candidate_sha256"] == fixtures["candidate_sha256"]
            && record["application_sha256"] == identities["application_sha256"]
            && record["profile_sha256"] == identities["profile_sha256"]
            && record["font_sha256"] == FONT_SHA256
            && record["cue_sha256"] == sha256(CUE)
            && record["fixture_sha256"] == fixture["encoded"]["sha256"]
            && record["decoded_source_sha256"] == fixture["cpu_reference_sha256"]
            && record["composited_sha256"] != record["decoded_source_sha256"]
            && record["cpu_output_sha256"] != record["fixture_sha256"]
            && record["cpu_output_bytes"]
                .as_u64()
                .is_some_and(|bytes| (1..=1024 * 1024).contains(&bytes))
            && record["ticks_ms"] == json!(TICKS_MS)
            && record["cpu_native_arguments_verified"] == true
            && record["device_bound_plan_pending"] == true
            && record["release_qualified"] == false,
        "The caption input observation differs from the selected candidate or fixed source"
    );
    let closure = &record["owner_closure"];
    let settled = [
        "child_spawned",
        "child_reaped",
        "outputs_joined",
        "namespace_cleaned",
        "coordinator_joined",
    ];
    fields(
        closure,
        &[
            "session_id",
            "child_spawned",
            "child_reaped",
            "outputs_joined",
            "namespace_cleaned",
            "coordinator_joined",
        ],
    )?;
    ensure!(
        closure["session_id"].as_u64().is_some_and(|id| id != 0)
            && settled.into_iter().all(|fact| closure[fact] == true),
        "The fixed caption CPU observation did not close its native owner"
    );
    let cpu_argv: Vec<String> = serde_json::from_value(record["cpu_argv"].clone())?;
    validate_cpu_argv(&cpu_argv)?;
    validate_pixel_rows(&record["pixels"])
}

pub(super) fn add_if_present(
    document: &mut Value,
    policy: &Value,
    fixtures: &Value,
    summary_version: u64,
    products: &mut Vec<PreparedEncode>,
) -> Result<()> {
    let Some(record) = fixtures.get(CORPUS_FIELD) else {
        return Ok(());
    };
    ensure!(
        summary_version == COMPACT_PRODUCT_SUMMARY,
        "Caption preparation requires compact owner inputs"
    );
    let case = product_case(policy, CASE, "nvidia-nvenc")?;
    validate_record(record, document, fixtures)?;
    let input = json!({"input_sha256":sha256(&serde_json::to_vec(&json!({
        "case":case, "record":record, "identities":document["cpu_reference"]["input"]["identities"],
    }))?)});
    products.push(PreparedEncode::new(
        CASE,
        1,
        PREPARATION_SCOPE,
        &input,
        recipe(),
    )?);
    document["unresolved_product_input_ids"]
        .as_array_mut()
        .context("Missing unresolved product case inventory")?
        .retain(|case| case != CASE);
    Ok(())
}

pub(crate) fn self_check() -> Result<()> {
    // Pure structural controls. No artifact and no reviewed device plan are created.
    let mut recipe_argv = CPU_REQUIRED
        .iter()
        .flat_map(|&(name, value)| [name.to_owned(), value.to_owned()])
        .collect::<Vec<_>>();
    recipe_argv.splice(0..0, ["-f".into(), "matroska".into()]);
    recipe_argv.extend(["-noautoscale", "-f", "matroska", "@owned_staging@"].map(str::to_owned));
    validate_cpu_argv(&recipe_argv)?;
    recipe_argv.insert(2, "h264_nvenc".into());
    ensure!(
        validate_cpu_argv(&recipe_argv).is_err(),
        "CPU caption accepted a GPU encoder"
    );
    let rows = (0..TICKS_MS.len()).map(|index| {
        let pixels = if cue_active(index) { 200 } else { 0 };
        json!({"frame":index, "active_luma_samples":pixels, "matching_luma_samples":pixels, "mse_milli":900})
    }).collect::<Vec<_>>();
    validate_pixel_rows(&json!(rows))?;
    recipe_argv.remove(2);
    check_record(&recipe_argv, &json!(rows))?;
    let mut changed = rows;
    changed[3]["active_luma_samples"] = json!(300);
    ensure!(
        validate_pixel_rows(&json!(changed)).is_err(),
        "Caption accepted the wrong cue window"
    );
    Ok(())
}

fn check_record(argv: &[String], pixels: &Value) -> Result<()> {
    // Synthetic control data only, never written as a candidate or device witness.
    let candidate = "a".repeat(64);
    let app = "b".repeat(64);
    let profile = "c".repeat(64);
    let source = "d".repeat(64);
    let decoded = "e".repeat(64);
    let mut document = json!({
        "release_qualified":false, "unresolved_product_input_ids":[CASE],
        "cpu_reference":{"input":{
            "identities":{"application_sha256":app,"profile_sha256":profile},
            "fixture":{"id":SOURCE,"encoded":{"bytes":512,"sha256":source},
                "cpu_reference_sha256":decoded,"decoded_bytes":589824,
                "stream":{"codec_name":"h264","codec_type":"video","profile":"Constrained Baseline",
                    "width":256,"height":256,"pix_fmt":"yuv420p","avg_frame_rate":"24/1",
                    "nb_read_packets":"6","color_range":"tv","color_space":"bt709",
                    "color_transfer":"bt709","color_primaries":"bt709"}
            },
        }},
    });
    let good = json!({
        "schema_version":1,"scope":PREPARATION_SCOPE,"candidate_sha256":candidate,
        "application_sha256":app,"profile_sha256":profile, "ffmpeg_sha256":"1".repeat(64),
        "ffprobe_sha256":"2".repeat(64),"font_sha256":FONT_SHA256,"cue_sha256":sha256(CUE),
        "fixture_sha256":source,"decoded_source_sha256":decoded,"composited_sha256":"3".repeat(64),
        "cpu_readback_sha256":"4".repeat(64),"cpu_plan_sha256":"5".repeat(64),
        "cpu_output_sha256":"6".repeat(64),"cpu_output_bytes":42024,"cpu_argv":argv,
        "ticks_ms":TICKS_MS,"pixels":pixels,"cpu_native_arguments_verified":true,
        "owner_closure":{"session_id":1,"child_spawned":true,"child_reaped":true,
            "outputs_joined":true,"namespace_cleaned":true,"coordinator_joined":true},
        "device_bound_plan_pending":true,"release_qualified":false,
    });
    let mut corpus = json!({"candidate_sha256":candidate});
    let policy = nw_domain::commands::decode_json(super::CASE_POLICY)?;
    let mut rows = Vec::new();
    add_if_present(
        &mut document,
        &policy,
        &corpus,
        COMPACT_PRODUCT_SUMMARY,
        &mut rows,
    )?;
    ensure!(
        rows.is_empty() && document["unresolved_product_input_ids"] == json!([CASE]),
        "A historical corpus invented a caption preparation"
    );
    for (pointer, wrong) in [
        ("/candidate_sha256", json!("7".repeat(64))),
        ("/font_sha256", json!("8".repeat(64))),
        ("/ticks_ms/1", json!(43)),
        ("/owner_closure/child_reaped", json!(false)),
        ("/cpu_native_arguments_verified", json!(false)),
        ("/device_bound_plan_pending", json!(false)),
        ("/release_qualified", json!(true)),
    ] {
        let mut tampered = good.clone();
        *tampered
            .pointer_mut(pointer)
            .context("Missing caption control field")? = wrong;
        corpus[CORPUS_FIELD] = tampered;
        ensure!(
            add_if_present(
                &mut document,
                &policy,
                &corpus,
                COMPACT_PRODUCT_SUMMARY,
                &mut rows
            )
            .is_err()
                && rows.is_empty()
                && document["unresolved_product_input_ids"] == json!([CASE]),
            "A changed caption control was accepted at {pointer}"
        );
    }
    corpus[CORPUS_FIELD] = good;
    add_if_present(
        &mut document,
        &policy,
        &corpus,
        COMPACT_PRODUCT_SUMMARY,
        &mut rows,
    )?;
    ensure!(
        rows.len() == 1
            && rows[0].case == CASE
            && rows[0].binding["status"] == "owner_run_pending"
            && document["unresolved_product_input_ids"] == json!([])
            && document["release_qualified"] == false,
        "The bounded test record did not create exactly one pending caption row"
    );
    Ok(())
}
