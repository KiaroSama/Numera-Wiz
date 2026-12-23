use super::*;
use clap::Parser;

const CLIP: &str = "36f09254-96be-4da5-9ccb-9c1525e35919";
const EFFECT: &str = "b73515ba-a093-4828-a5cf-3b53da6c93f8";
const KEY: &str = "b15b891e-7a8e-42cd-8cf8-7c60c38a2197";

#[derive(Parser)]
struct ClipCli {
    #[command(subcommand)]
    command: projects::Clips,
}

fn request(verb: &str, extra: &[&str]) -> anyhow::Result<commands::Request> {
    let args = [
        "test",
        verb,
        "--project",
        CLIP,
        "--expected-revision",
        "4",
        "--clip",
        CLIP,
        "--replay-scope",
        "retained-scope",
        "--idempotency-key",
        "same-curve-edit",
    ];
    let command = ClipCli::try_parse_from(args.into_iter().chain(extra.iter().copied()))?.command;
    prepare(Command::Clips(command))
}

pub(super) fn exercise() {
    let identity = json!([{"input_code":0,"output_code":0},{"input_code":255,"output_code":255}]);
    let add = request("add-curves", &["--red", "0:10,128:185,255:245"]).unwrap();
    assert_eq!(add.command.id, "effects.add");
    assert_eq!(
        add.params,
        json!({"clip_id":CLIP,"effect":{"capability_id":"nw.video.color.curves",
            "signal_domain":"rgb8","bypass":false,"settings":{"interpolation":"pchip",
                "master":identity,"red":[{"input_code":0,"output_code":10},
                    {"input_code":128,"output_code":185},{"input_code":255,"output_code":245}],
                "green":identity,"blue":identity}}})
    );
    let hold = json!({"id":KEY,"source_time":{"num":"1","den":"4"},"enabled":false});
    let hold_arg = hold.to_string();
    let update_args = [
        "--effect",
        EFFECT,
        "--index",
        "0",
        "--master",
        "0:255,255:0",
        "--red",
        "0:14,255:241",
        "--green",
        "0:24,255:231",
        "--blue",
        "0:34,255:221",
        "--bypass",
        "--enable-key",
        &hold_arg,
    ];
    let update = request("update-curves", &update_args).unwrap();
    assert_eq!(update.command.id, "effects.update");
    assert_eq!(
        update.params,
        json!({"clip_id":CLIP,"effect_id":EFFECT,"index":0,
            "effect":{"capability_id":"nw.video.color.curves","signal_domain":"rgb8",
                "bypass":true,"enable_keys":[hold],"settings":{"interpolation":"pchip",
                    "master":[{"input_code":0,"output_code":255},{"input_code":255,"output_code":0}],
                    "red":[{"input_code":0,"output_code":14},{"input_code":255,"output_code":241}],
                    "green":[{"input_code":0,"output_code":24},{"input_code":255,"output_code":231}],
                    "blue":[{"input_code":0,"output_code":34},{"input_code":255,"output_code":221}]}}})
    );
    let project = update.project.unwrap();
    assert_eq!(project.id, CLIP);
    assert_eq!(project.expected_revision.as_deref(), Some("4"));
    assert_eq!(update.replay_scope.as_deref(), Some("retained-scope"));
    assert_eq!(update.idempotency_key.as_deref(), Some("same-curve-edit"));
    assert_eq!(
        request("update-curves", &update_args).unwrap().request_id,
        update.request_id
    );
    let neutral = request("update-curves", &["--effect", EFFECT]).unwrap();
    for channel in ["master", "red", "green", "blue"] {
        assert_eq!(neutral.params["effect"]["settings"][channel], identity);
    }
    assert_eq!(neutral.params["effect"]["bypass"], false);

    for invalid in [
        "",
        "0:0",
        "0:0,255:256",
        "0:0,9:7,9:2,255:255",
        "3:0,255:255",
    ] {
        assert!(
            request("add-curves", &["--blue", invalid]).is_err(),
            "{invalid}"
        );
    }
    let excess = (0..16)
        .map(|code| format!("{code}:{code}"))
        .chain(["255:255".into()])
        .collect::<Vec<_>>()
        .join(",");
    assert!(request("add-curves", &["--master", &excess]).is_err());
    assert!(request("update-curves", &["--green", "0:0,255:255"]).is_err());
}
