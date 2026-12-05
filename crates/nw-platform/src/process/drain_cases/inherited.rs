//! Exercise pre-EOF inherited pipes through the ordinary process supervisor.
use super::observe_exited_primary;
use crate::process::run;
use nw_domain::execution::TERMINATION_GRACE_SECONDS;
use rustix::{
    fs::{CWD, Mode, OFlags, mkfifoat, open},
    io::Errno,
    process::{Pid, test_kill_process_group},
};
use std::{
    fs::File,
    io::{ErrorKind, Write},
    path::Path,
    time::Duration,
};
use tokio::time::{Instant, sleep, timeout};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};

const STAGE_DEADLINE: Duration = Duration::from_secs(5);
const OBSERVATION_LIMIT: Duration = Duration::from_secs(4);
const LATE_STDOUT: &str = "late stdout\n";
const LATE_STDERR: &str = "late stderr\n";
// The primary records its PID out of band. The descendant alone owns the gate
// reader and writes both pipe markers only after receiving the release token.
const PRODUCER: &str = r#"
(
    IFS= read -r permit < "$2" && [ "$permit" = release ] || exit 11
    printf '%s\n' 'late stdout'
    printf '%s\n' 'late stderr' >&2
) &
printf '%s\n' "$$" > "$1" || exit 12
exit 0
"#;

#[derive(Clone, Copy, Debug)]
enum Case {
    LateOutput,
    HeldUntilDeadline,
}

async fn recorded_leader(path: &Path) -> Pid {
    loop {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                if let Some(pid) = text.strip_suffix('\n') {
                    return Pid::from_raw(pid.parse().unwrap()).unwrap();
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => panic!("Read the fixture primary identity: {error}"),
        }
        sleep(Duration::from_millis(5)).await;
    }
}

async fn connected_gate(path: &Path) -> File {
    loop {
        match open(
            path,
            OFlags::WRONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(writer) => return writer.into(),
            Err(Errno::NXIO) => sleep(Duration::from_millis(5)).await,
            Err(error) => panic!("Connect to the fixture descendant: {error}"),
        }
    }
}

async fn exercise_inherited_writer(case: Case) {
    let root = tempfile::tempdir().unwrap();
    let primary_stamp = root.path().join("primary pid");
    let gate_path = root.path().join("descendant gate");
    mkfifoat(CWD, &gate_path, Mode::RUSR | Mode::WUSR).unwrap();
    let args = [
        "-c".into(),
        PRODUCER.into(),
        "inherited-drain".into(),
        primary_stamp.to_str().unwrap().into(),
        gate_path.to_str().unwrap().into(),
    ];
    let start = Instant::now();
    let work = AbortOnDropHandle::new(tokio::spawn(async move {
        run(
            Path::new("/bin/sh"),
            &args,
            STAGE_DEADLINE,
            64,
            CancellationToken::new(),
        )
        .await
    }));
    let (primary, mut gate) = timeout(OBSERVATION_LIMIT, async {
        let primary = recorded_leader(&primary_stamp).await;
        assert_eq!(observe_exited_primary(primary).await.exit_status(), Some(0));
        (primary, connected_gate(&gate_path).await)
    })
    .await
    .unwrap_or_else(|_| {
        panic!("Primary exit and live inherited writer were not observed for {case:?}")
    });

    if matches!(case, Case::LateOutput) {
        gate.write_all(b"release\n").unwrap();
    }
    let bound = STAGE_DEADLINE + Duration::from_secs(TERMINATION_GRACE_SECONDS + 1);
    let result = timeout(bound, work)
        .await
        .unwrap_or_else(|_| panic!("Ordinary supervised settlement remained open for {case:?}"))
        .unwrap();
    // Keep the writer open through settlement. The held case cannot finish by
    // receiving either the release token or an EOF from the test.
    drop(gate);
    match case {
        Case::LateOutput => {
            let output = result.unwrap();
            assert_eq!(output.exit_code, Some(0));
            assert_eq!(output.stdout, LATE_STDOUT.as_bytes());
            assert_eq!(output.stderr_tail, LATE_STDERR);
            assert_eq!(output.diagnostic_bytes, LATE_STDERR.len() as u64);
        }
        Case::HeldUntilDeadline => {
            let error = result.unwrap_err();
            assert_eq!(error.code, "PROCESS_TIMEOUT");
            assert_eq!(
                error.message,
                "Owned process stage exceeded its reviewed deadline"
            );
            assert!(start.elapsed() >= STAGE_DEADLINE);
        }
    }
    assert_eq!(test_kill_process_group(primary), Err(Errno::SRCH));
}

pub(super) async fn run_cases() {
    tokio::join!(
        exercise_inherited_writer(Case::LateOutput),
        exercise_inherited_writer(Case::HeldUntilDeadline),
    );
}
