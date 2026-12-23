//! Hosted process fault fixture, never part of the ordinary package.
#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "nw-process-fixture/custody.rs"]
mod custody;
#[cfg(windows)]
#[path = "nw-process-fixture/held.rs"]
mod held;
#[path = "nw-process-fixture/relay.rs"]
mod relay;
use std::io::Write;
fn main() -> std::process::ExitCode {
    let args = std::env::args().collect::<Vec<_>>();
    #[cfg(all(windows, target_arch = "x86_64"))]
    if args.get(1).is_some_and(|mode| mode == "wddm-custody") {
        return custody::verify(&args);
    }
    #[cfg(windows)]
    if matches!(args.as_slice(), [_, mode] if mode == "direct-drain") {
        let mut stdout = std::io::stdout().lock();
        return if stdout
            .write_all(b"direct-drain-fixture")
            .and_then(|()| stdout.flush())
            .is_ok()
        {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        };
    }
    #[cfg(windows)]
    if args.get(1).is_some_and(|mode| {
        matches!(
            mode.as_str(),
            "direct-held-progress"
                | "direct-held-progress-deadline"
                | "direct-progress-descendant"
                | "direct-progress-descendant-deadline"
        )
    }) {
        return held::direct_progress(&args);
    }
    nw_platform::init_logging();
    tracing::info!("Hosted process fixture starting");
    match args.get(1).map(String::as_str) {
        #[cfg(windows)]
        Some("held-seekable") => held::run(&args),
        Some("relay-descendant") => {
            // Keep inherited output handles alive after the primary exits.
            // The session must settle the descendant before reporting closure.
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("sleep")
                .spawn()
                .unwrap();
            drop(child);
            let mut relay_args = args.clone();
            relay_args[1] = "relay-two-input".into();
            relay::run(&relay_args)
        }
        Some("relay-roundtrip") => {
            if args.len() < 4 {
                return std::process::ExitCode::FAILURE;
            }
            for argument in &args[4..] {
                println!("ARG {}", hex::encode(argument.as_bytes()));
            }
            let mut relay_args = args[..4].to_vec();
            relay_args[1] = "relay-two-input".into();
            relay::run(&relay_args)
        }
        Some(
            "relay-two-input"
            | "relay-two-input-interleaved"
            | "relay-slow-tail"
            | "relay-open-stall"
            | "relay-read-stall"
            | "relay-early-exit",
        ) => relay::run(&args),
        Some("flood") => {
            tracing::debug!("Producing deterministic bounded fixture output");
            let block = [b'x'; 8192];
            for _ in 0..256 {
                if std::io::stdout().write_all(&block).is_err() {
                    break;
                }
                let _ = std::io::stderr().write_all(&block);
            }
            std::process::ExitCode::SUCCESS
        }
        Some("sleep") => {
            tracing::warn!("WARNING: Waiting for supervisor cancellation");
            std::thread::sleep(std::time::Duration::from_secs(20));
            std::process::ExitCode::SUCCESS
        }
        Some("stream-sleep") => {
            std::io::stdout().write_all(&[b'x'; 4096]).unwrap();
            std::io::stdout().flush().unwrap();
            std::thread::sleep(std::time::Duration::from_secs(20));
            std::process::ExitCode::SUCCESS
        }
        Some("hold-destination" | "try-destination") => {
            let Some(path) = args.get(2).map(std::path::PathBuf::from) else {
                tracing::error!("Destination fixture requires an absolute output");
                return std::process::ExitCode::FAILURE;
            };
            let result = (|| {
                let parent =
                    nw_platform::files::DirectoryStamp::capture_resolved(path.parent().unwrap())?;
                let destination =
                    nw_platform::claims::Destination::reviewed(&path, &parent.object_identity()?)?;
                nw_platform::claims::DestinationClaims::try_acquire(vec![destination])
            })();
            match result {
                Ok(_claims) => {
                    if args[1] == "hold-destination" {
                        println!("CLAIM_READY");
                        std::io::stdout().flush().unwrap();
                        // The supervisor can terminate this bounded fixture to test crash unlock.
                        std::thread::sleep(std::time::Duration::from_secs(50));
                    }
                    std::process::ExitCode::SUCCESS
                }
                Err(error) => {
                    println!("{}", error.code);
                    tracing::warn!(code = %error.code, "Destination fixture could not acquire publication");
                    std::process::ExitCode::from(4)
                }
            }
        }
        Some("failure") => {
            tracing::error!("Deterministic process failure");
            std::process::ExitCode::from(9)
        }
        Some("no-output") => std::process::ExitCode::SUCCESS,
        _ => {
            tracing::error!("Unknown fixture mode");
            std::process::ExitCode::FAILURE
        }
    }
}
