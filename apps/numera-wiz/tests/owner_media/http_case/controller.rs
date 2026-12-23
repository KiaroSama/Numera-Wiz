//! Start the normal scoped HTTP controller and observe the actual ready endpoint.
use super::{Cli, Duration, Path, Stdio};
use serde_json::json;

pub(super) const DEFAULT_PORT: u16 = 1578;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Port {
    Default,
    Nondefault,
}

pub(super) async fn start_controller(
    cli: &Cli,
    token_file: &Path,
    evidence: &Path,
    requested: Port,
) -> (tokio::process::Child, u16) {
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    let mut attempt = 1;
    'launch: loop {
        let reservation = (requested == Port::Nondefault)
            .then(|| std::net::TcpListener::bind("127.0.0.1:0").unwrap());
        let port = reservation.as_ref().map_or(DEFAULT_PORT, |bind| {
            let port = bind.local_addr().unwrap().port();
            assert_ne!(port, DEFAULT_PORT);
            port
        });
        let server_log = match requested {
            Port::Default => evidence.join("http-controller-default-stderr.log"),
            Port::Nondefault => evidence.join(format!("http-controller-stderr-{attempt}.log")),
        };
        let log = std::fs::File::create_new(&server_log).unwrap();
        drop(reservation);
        let mut command = cli.command();
        command.arg("serve");
        if requested == Port::Nondefault {
            command.args(["--port", &port.to_string()]);
        }
        let mut server = command
            .args(["--access-profile", "operator", "--token-file"])
            .arg(token_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let endpoint = json!(format!("http://127.0.0.1:{port}")).to_string();
        let endpoint_field = format!("endpoint={}", endpoint.escape_debug());
        loop {
            if let Some(status) = server.try_wait().unwrap() {
                let log = std::fs::read_to_string(&server_log).unwrap();
                let port_in_use = log.lines().any(|line| {
                    line.split_once(" [ERROR] Operation failed ")
                        .is_some_and(|(_, fields)| {
                            fields
                                .split_ascii_whitespace()
                                .any(|field| field == "code=PORT_IN_USE")
                        })
                });
                if requested == Port::Nondefault
                    && attempt == 1
                    && !status.success()
                    && port_in_use
                    && !token_file.exists()
                    && std::time::Instant::now() < deadline
                {
                    attempt += 1;
                    continue 'launch;
                }
                panic!(
                    "HTTP controller exited before protected credential export: {status}; {log}"
                );
            }
            if token_file.is_file()
                && std::fs::read_to_string(&server_log)
                    .unwrap()
                    .lines()
                    .any(|line| {
                        line.split_once(" [INFO] Scoped HTTP API/MCP ready; credential omitted ")
                            .is_some_and(|(_, fields)| {
                                fields
                                    .split_ascii_whitespace()
                                    .any(|field| field == endpoint_field)
                            })
                    })
            {
                return (server, port);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "HTTP controller startup deadline exceeded; {}",
                std::fs::read_to_string(&server_log).unwrap()
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}
