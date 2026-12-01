//! Run the actual typed migration CLI and bounded authenticated owner requests.

pub(super) async fn migration_cli(root: &std::path::Path, args: &[&str]) -> serde_json::Value {
    let started = std::time::Instant::now();
    let label = args
        .iter()
        .copied()
        .take_while(|arg| {
            matches!(
                *arg,
                "maintenance"
                    | "promotion"
                    | "initialization"
                    | "restore"
                    | "plan"
                    | "accept"
                    | "inspect"
                    | "migrate"
                    | "access"
                    | "replay-scope"
                    | "create"
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    eprintln!("NW_MIGRATION_CLI_STEP_START:{label}");
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_numera-wiz"));
    command
        .arg("--data-dir")
        .arg(root)
        .args(args)
        .kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(60), command.output())
        .await
        .unwrap_or_else(|_| panic!("Native CLI step {label} exceeded its 60-second deadline"))
        .unwrap();
    assert!(
        output.stdout.len() <= nw_domain::commands::MAX_RESULT_BYTES,
        "CLI result exceeded bounded JSON"
    );
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "CLI JSON failed:{}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert!(
        output.status.success() && response["ok"] == true,
        "CLI migration failed:{response};{}",
        String::from_utf8_lossy(&output.stderr)
    );
    eprintln!(
        "NW_MIGRATION_CLI_STEP_FINISH:{label}:{}ms",
        started.elapsed().as_millis()
    );
    response
}
pub(super) async fn migration_owner_http(
    root: &std::path::Path,
    request: &nw_domain::commands::Request,
) -> serde_json::Value {
    let runtime = root.join("runtime/owner.json");
    let record: serde_json::Value =
        serde_json::from_slice(&nw_platform::security::read_private(&runtime, 16384).unwrap())
            .unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .unwrap();
    let started = std::time::Instant::now();
    eprintln!("NW_MIGRATION_HTTP_STEP_START:{}", request.command.id);
    let mut response = client
        .post(format!(
            "http://127.0.0.1:{}/api/v1/commands",
            record["port"].as_u64().unwrap()
        ))
        .bearer_auth(record["bearer"].as_str().unwrap())
        .json(request)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.unwrap() {
        assert!(bytes.len().saturating_add(chunk.len()) <= nw_domain::commands::MAX_RESULT_BYTES);
        bytes.extend_from_slice(&chunk);
    }
    let response: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        response["ok"], true,
        "Actual protected owner request failed:{response}"
    );
    eprintln!(
        "NW_MIGRATION_HTTP_STEP_FINISH:{}:{}ms",
        request.command.id,
        started.elapsed().as_millis()
    );
    response
}
