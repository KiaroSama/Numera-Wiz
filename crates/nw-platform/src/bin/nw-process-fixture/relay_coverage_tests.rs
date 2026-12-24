//! Offline deterministic unit tests for the process fixture byte oracle and relay client.
use super::*;

fn expected_stream(id: usize) -> Vec<u8> {
    let total = LENGTHS[id];
    let tail_at = total - 18;
    let mut data = Vec::with_capacity(total);
    for at in 0..total {
        let byte = if at >= tail_at {
            TAILS[id][at - tail_at]
        } else {
            ((at * 17 + id * 73) % 256) as u8
        };
        data.push(byte);
    }
    data
}

#[test]
fn oracle_accepts_exact_streams_and_finishes_for_both_ids() {
    for id in [0, 1] {
        let stream = expected_stream(id);
        let mut oracle = Oracle::new(id);
        for chunk in stream.chunks(4096) {
            oracle.accept(chunk).expect("valid oracle chunk");
        }
        oracle.eof = true;
        oracle.finish().expect("valid oracle finish");
    }
}

#[test]
fn oracle_rejects_append_mismatch_and_incomplete_finish() {
    let mut oracle = Oracle::new(0);
    let stream = expected_stream(0);
    oracle.accept(&stream).expect("exact stream");
    assert_eq!(oracle.accept(&[0]).unwrap_err().to_string(), "input append");

    let mut wrong_body = Oracle::new(0);
    let mut first = stream[..16].to_vec();
    first[7] ^= 0xff;
    assert_eq!(
        wrong_body.accept(&first).unwrap_err().to_string(),
        "independent input oracle mismatch"
    );

    let mut wrong_tail = Oracle::new(1);
    let mut s1 = expected_stream(1);
    *s1.last_mut().expect("tail byte") ^= 0x01;
    assert_eq!(
        wrong_tail.accept(&s1).unwrap_err().to_string(),
        "independent input oracle mismatch"
    );

    let mut no_eof = Oracle::new(0);
    no_eof.accept(&stream).expect("full bytes");
    assert_eq!(
        no_eof.finish().unwrap_err().to_string(),
        "input length, tail or EOF mismatch"
    );

    let mut short = Oracle::new(0);
    short.accept(&stream[..100]).expect("prefix");
    short.eof = true;
    assert_eq!(
        short.finish().unwrap_err().to_string(),
        "input length, tail or EOF mismatch"
    );
}

#[test]
fn run_rejects_wrong_arg_count_early_exit_and_invalid_endpoints() {
    assert_eq!(run(&[]), std::process::ExitCode::from(88));
    assert_eq!(
        run(&["fixture".into(), "relay-two-input".into(), "a".into()]),
        std::process::ExitCode::from(88)
    );
    assert_eq!(
        run(&[
            "fixture".into(),
            "relay-two-input".into(),
            "a".into(),
            "b".into(),
            "c".into(),
        ]),
        std::process::ExitCode::from(88)
    );
    assert_eq!(
        run(&[
            "fixture".into(),
            "relay-early-exit".into(),
            "invalid-0".into(),
            "invalid-1".into(),
        ]),
        std::process::ExitCode::from(88)
    );
    for mode in [
        "relay-open-stall",
        "relay-read-stall",
        "relay-two-input-interleaved",
    ] {
        assert_eq!(
            run(&[
                "fixture".into(),
                mode.into(),
                "invalid-0".into(),
                "invalid-1".into(),
            ]),
            std::process::ExitCode::from(88),
            "mode={mode}"
        );
    }
}

#[cfg(unix)]
mod unix_cases {
    use super::*;

    fn make_fifo(dir: &std::path::Path, name: &str) -> String {
        let path = dir.join(name);
        rustix::fs::mkfifoat(
            rustix::fs::CWD,
            &path,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        )
        .expect("mkfifo");
        path.to_str().expect("utf8 fifo path").to_owned()
    }

    fn spawn_writer(path: String, id: usize) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .expect("open fifo writer");
            let data = expected_stream(id);
            for chunk in data.chunks(4096) {
                file.write_all(chunk).expect("write fifo chunk");
            }
        })
    }

    #[test]
    fn unix_client_rejects_missing_and_regular_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("missing-fifo");
        assert!(
            Client::open(
                missing.to_str().expect("utf8"),
                Instant::now() + Duration::from_secs(1)
            )
            .is_err()
        );

        let regular = dir.path().join("regular.bin");
        std::fs::write(&regular, b"not a fifo").expect("write regular");
        let err = Client::open(
            regular.to_str().expect("utf8"),
            Instant::now() + Duration::from_secs(1),
        )
        .err()
        .expect("regular file must fail");
        assert_eq!(err.to_string(), "client endpoint is not FIFO");
    }

    #[test]
    fn unix_read_once_covers_wouldblock_data_eof_and_timeout() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fifo = make_fifo(dir.path(), "single.fifo");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut client = Client::open(&fifo, deadline).expect("open fifo");
        let mut oracle = Oracle::new(0);

        // No writer yet -> non-blocking read returns None (WouldBlock/unstarted 0).
        read_once(&mut client, &mut oracle, false, deadline).expect("would block ok");
        assert!(!oracle.eof);

        // Already-expired deadline fails before touching the descriptor.
        let expired = Instant::now() - Duration::from_secs(1);
        let err = read_once(&mut client, &mut oracle, false, expired).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);

        let writer = spawn_writer(fifo, 0);
        while !oracle.eof {
            read_once(&mut client, &mut oracle, false, deadline).expect("read fifo");
        }
        writer.join().expect("writer join");
        oracle.finish().expect("oracle finish");
    }

    #[test]
    fn unix_exercise_and_run_roundtrip_two_input_modes_over_fifos() {
        for mode in [
            "relay-two-input",
            "relay-two-input-interleaved",
            "relay-slow-tail",
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let p0 = make_fifo(dir.path(), "in0.fifo");
            let p1 = make_fifo(dir.path(), "in1.fifo");
            let w0 = spawn_writer(p0.clone(), 0);
            let w1 = spawn_writer(p1.clone(), 1);
            exercise(mode, [&p0, &p1]).expect("exercise ok");
            w0.join().expect("w0");
            w1.join().expect("w1");
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let p0 = make_fifo(dir.path(), "r0.fifo");
        let p1 = make_fifo(dir.path(), "r1.fifo");
        let w0 = spawn_writer(p0.clone(), 0);
        let w1 = spawn_writer(p1.clone(), 1);
        assert_eq!(
            run(&["fixture".into(), "relay-two-input".into(), p0, p1]),
            std::process::ExitCode::SUCCESS
        );
        w0.join().expect("w0");
        w1.join().expect("w1");
    }
}

#[cfg(windows)]
mod windows_cases {
    use super::*;

    #[test]
    fn windows_client_rejects_bad_pipe_names_and_expired_deadline() {
        let future = Instant::now() + Duration::from_secs(1);
        for bad in [
            r"\\.\pipe\other-prefix",
            r"C:\not-a-pipe",
            r"\\.\pipe\numera-wiz-bad\0name",
        ] {
            let candidate = bad.replace(r"\0", "\0");
            assert_eq!(
                Client::open(&candidate, future)
                    .err()
                    .expect("bad name")
                    .to_string(),
                "invalid private fixture endpoint"
            );
        }

        let too_long = format!(r"\\.\pipe\numera-wiz-{}", "a".repeat(250));
        assert_eq!(
            Client::open(&too_long, future)
                .err()
                .expect("too long")
                .to_string(),
            "invalid private fixture endpoint"
        );

        let expired = Instant::now() - Duration::from_secs(1);
        let err = Client::open(r"\\.\pipe\numera-wiz-expired", expired)
            .err()
            .expect("expired");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);

        let missing = format!(r"\\.\pipe\numera-wiz-missing-{}", uuid::Uuid::new_v4());
        assert!(Client::open(&missing, future).is_err());
    }
}
