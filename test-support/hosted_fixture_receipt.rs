//! Retain only explicitly opted-in, assertion-backed hosted fixture observations.
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write as _,
    path::Path,
};
use tokio_util::sync::CancellationToken;

pub fn emit(producer: &str, ffmpeg: &Path, ffprobe: &Path, cases: Value) {
    let Some(destination) = env::var_os("NW_HOSTED_FIXTURE_RECEIPT") else {
        return;
    };
    assert_eq!(env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::consts::OS, "linux");
    assert_eq!(std::env::consts::ARCH, "x86_64");
    let source = env::var("NW_SOURCE_SHA").expect("Hosted fixture source SHA");
    assert_eq!(source.len(), 40);
    let exact_identity = |path: &Path| {
        nw_platform::files::identity(path, &CancellationToken::new())
            .expect("Hash the file actually used by the hosted fixture")
            .sha256
    };
    let executable = env::current_exe().expect("Find the hosted fixture executable");
    let record = json!({
        "schema_version": 1,
        "producer": producer,
        "repository": env::var("GITHUB_REPOSITORY").unwrap(),
        "event": env::var("GITHUB_EVENT_NAME").unwrap(),
        "source_sha": source,
        "run_id": env::var("GITHUB_RUN_ID").unwrap(),
        "attempt": env::var("GITHUB_RUN_ATTEMPT").unwrap().parse::<u64>().unwrap(),
        "platform": "linux-x64",
        "runner_version": format!("ubuntu24/{}", env::var("ImageVersion").unwrap()),
        "harness_sha256": exact_identity(&executable),
        "ffmpeg_sha256": exact_identity(ffmpeg),
        "ffprobe_sha256": exact_identity(ffprobe),
        "cases": cases,
    });
    let destination = Path::new(&destination);
    fs::create_dir_all(destination.parent().expect("Receipt parent directory")).unwrap();
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .unwrap();
    writeln!(file, "{}", serde_json::to_string(&record).unwrap()).unwrap();
    file.sync_all().unwrap();
}
