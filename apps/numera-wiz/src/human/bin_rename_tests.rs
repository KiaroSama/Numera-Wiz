//! Verify the typed project rename command envelopes.
use super::*;
use clap::Parser;

pub(super) fn exercise(id: &str) {
    let args = crate::Args::try_parse_from([
        "numera-wiz",
        "bins",
        "rename",
        "--project",
        id,
        "--expected-revision",
        "4",
        "--bin",
        id,
        "--name",
        "Édit selects",
        "--replay-scope",
        "scope-id",
        "--idempotency-key",
        "rename-bin",
    ])
    .unwrap();
    let Some(crate::Mode::Bins { command }) = args.command else {
        panic!("Expected the typed bins CLI");
    };
    let rename = prepare(Command::Bins(command)).unwrap();
    assert_eq!(rename.command.id, nw_domain::projects::BIN_UPDATE);
    assert_eq!(rename.project.as_ref().unwrap().id, id);
    assert_eq!(
        rename.project.unwrap().expected_revision.as_deref(),
        Some("4")
    );
    assert_eq!(rename.params, json!({"bin_id":id,"name":"Édit selects"}));
    assert_eq!(rename.idempotency_key.as_deref(), Some("rename-bin"));
    clip_rename(id);
}

fn clip_rename(id: &str) {
    let parse = |name| {
        let args = crate::Args::try_parse_from([
            "numera-wiz",
            "clips",
            "rename",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--name",
            name,
            "--replay-scope",
            "scope-id",
            "--idempotency-key",
            "rename-clip",
        ])
        .unwrap();
        let Some(crate::Mode::Clips { command }) = args.command else {
            panic!("Expected the typed clips CLI");
        };
        prepare(Command::Clips(command))
    };
    let request = parse("Édit — first take").unwrap();
    assert_eq!(
        request.command.id,
        nw_domain::projects::clip_rename::COMMAND
    );
    let project = request.project.as_ref().unwrap();
    assert_eq!(project.id, id);
    assert_eq!(project.expected_revision.as_deref(), Some("4"));
    assert_eq!(
        request.params,
        json!({"clip_id":id,"name":"Édit — first take"})
    );
    assert_eq!(request.idempotency_key.as_deref(), Some("rename-clip"));
    assert_eq!(request.replay_scope.as_deref(), Some("scope-id"));
    assert!(parse(&"é".repeat(65)).is_err());
}
