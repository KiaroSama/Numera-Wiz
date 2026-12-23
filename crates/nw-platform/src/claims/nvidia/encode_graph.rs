//! Validate each reviewed native HEVC or AV1 encoder and upload profile.

use nw_domain::avc_export::NativeNvencProfile;

fn unique_option<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let mut values = args.windows(2).filter(|pair| pair[0] == flag);
    let value = values.next()?[1].as_str();
    values.next().is_none().then_some(value)
}

pub(super) fn matches(profile: NativeNvencProfile, args: &[String]) -> bool {
    let (encoder_profile, upload, mirror) = match profile {
        NativeNvencProfile::HevcMainCqp18 => (
            "main",
            "format=nv12,hwupload",
            "hflip,setsar=1/1:max=65535,format=nv12,hwupload",
        ),
        NativeNvencProfile::HevcMain10Cqp18 => (
            "main10",
            "format=p010le,hwupload",
            "hflip,setsar=1/1:max=65535,format=p010le,hwupload",
        ),
        NativeNvencProfile::Av1MainCqp { qindex } => {
            return matches_av1(
                args,
                qindex,
                "format=nv12,hwupload",
                "hflip,setsar=1/1:max=65535,format=nv12,hwupload",
            );
        }
        NativeNvencProfile::Av1Main10Cqp { qindex } => {
            return matches_av1(
                args,
                qindex,
                "format=p010le,hwupload",
                "hflip,setsar=1/1:max=65535,format=p010le,hwupload",
            );
        }
        _ => return true,
    };
    [
        ("-c:v", "hevc_nvenc"),
        ("-profile:v", encoder_profile),
        ("-pix_fmt", "cuda"),
        ("-rc", "constqp"),
        ("-qp", "18"),
        ("-init_hw_device", "cuda=qualified:0"),
        ("-filter_hw_device", "qualified"),
    ]
    .into_iter()
    .all(|(flag, value)| unique_option(args, flag) == Some(value))
        && unique_option(args, "-filter:v")
            .is_some_and(|filter| filter == upload || filter == mirror)
        && (profile != NativeNvencProfile::HevcMain10Cqp18 || uses_held_decoder(args, "hevc"))
}

fn matches_av1(args: &[String], qindex: u8, upload: &str, mirror: &str) -> bool {
    let qindex = qindex.to_string();
    [
        ("-c:v", "av1_nvenc"),
        ("-pix_fmt", "cuda"),
        ("-rc", "constqp"),
        ("-b:v", "0"),
        ("-highbitdepth", "0"),
        ("-init_qpI", qindex.as_str()),
        ("-init_qpP", qindex.as_str()),
        ("-init_qpB", qindex.as_str()),
        ("-init_hw_device", "cuda=qualified:0"),
        ("-filter_hw_device", "qualified"),
        ("-hwaccel", "none"),
    ]
    .into_iter()
    .all(|(flag, expected)| unique_option(args, flag) == Some(expected))
        && unique_option(args, "-filter:v")
            .is_some_and(|filter| filter == upload || filter == mirror)
        && uses_held_decoder(args, "libdav1d")
        && args.iter().all(|arg| {
            !matches!(
                arg.as_str(),
                "-qp" | "-q" | "-q:v" | "-cq" | "-profile:v" | "-vf" | "-codec:v"
            )
        })
}

fn uses_held_decoder(args: &[String], expected_decoder: &str) -> bool {
    let Some(input) = args.iter().position(|arg| arg == "-i") else {
        return false;
    };
    let (before, after) = args.split_at(input);
    let mut decoders = before.windows(2).filter_map(|pair| {
        let stream = pair[0].strip_prefix("-c:")?;
        stream.parse::<u32>().ok()?;
        Some((stream, pair[1].as_str()))
    });
    let Some((stream, decoder)) = decoders.next() else {
        return false;
    };
    let mut maps = after.windows(2).filter(|pair| pair[0] == "-map");
    decoder == expected_decoder
        && decoders.next().is_none()
        && after.get(1).is_some_and(|arg| arg == "fd:")
        && !after.iter().skip(1).any(|arg| arg == "-i")
        && maps
            .next()
            .is_some_and(|pair| pair[1].strip_prefix("0:") == Some(stream))
        && maps.next().is_none()
}

#[cfg(test)]
pub(super) fn reviewed_cases() {
    reviewed_av1_cases();
    let main8 = NativeNvencProfile::HevcMainCqp18;
    let main10 = NativeNvencProfile::HevcMain10Cqp18;
    let mut args = [
        "-c:v",
        "hevc_nvenc",
        "-profile:v",
        "main",
        "-pix_fmt",
        "cuda",
        "-rc",
        "constqp",
        "-qp",
        "18",
        "-init_hw_device",
        "cuda=qualified:0",
        "-filter_hw_device",
        "qualified",
        "-filter:v",
        "format=nv12,hwupload",
    ]
    .map(str::to_owned)
    .to_vec();
    assert!(matches(main8, &args));
    assert!(!matches(main10, &args));
    args[15] = "hflip,setsar=1/1:max=65535,format=nv12,hwupload".into();
    assert!(matches(main8, &args));
    for (index, disallowed) in [
        (1, "libx265"),
        (3, "main10"),
        (9, "20"),
        (15, "format=p010le,hwupload"),
    ] {
        let mut tampered = args.clone();
        tampered[index] = disallowed.into();
        assert!(!matches(main8, &tampered));
    }
    let mut duplicate = args.clone();
    duplicate.extend(["-c:v", "libx265"].map(str::to_owned));
    assert!(!matches(main8, &duplicate));

    args[3] = "main10".into();
    args[15] = "hflip,setsar=1/1:max=65535,format=p010le,hwupload".into();
    args.splice(
        ..0,
        ["-c:1", "hevc", "-i", "fd:", "-map", "0:1"].map(str::to_owned),
    );
    assert!(matches(main10, &args));
    assert!(!matches(main8, &args));
    args[21] = "format=p010le,hwupload".into();
    assert!(matches(main10, &args));
    for (index, disallowed) in [
        (1, "h264"),
        (3, "other.mkv"),
        (5, "0:0"),
        (9, "main"),
        (21, "format=nv12,hwupload"),
    ] {
        let mut tampered = args.clone();
        tampered[index] = disallowed.into();
        assert!(!matches(main10, &tampered));
    }
    args.splice(..0, ["-c:2", "hevc"].map(str::to_owned));
    assert!(!matches(main10, &args));
}

#[cfg(test)]
fn reviewed_av1_cases() {
    for qindex in [0u8, 128, 255] {
        let first = NativeNvencProfile::Av1MainCqp { qindex };
        let second = NativeNvencProfile::Av1Main10Cqp { qindex };
        let q = qindex.to_string();
        for (profile, wrong, format) in [(first, second, "nv12"), (second, first, "p010le")] {
            let filter = format!("hflip,setsar=1/1:max=65535,format={format},hwupload");
            let args = [
                "-init_hw_device",
                "cuda=qualified:0",
                "-filter_hw_device",
                "qualified",
                "-hwaccel",
                "none",
                "-c:0",
                "libdav1d",
                "-i",
                "fd:",
                "-map",
                "0:0",
                "-c:v",
                "av1_nvenc",
                "-pix_fmt",
                "cuda",
                "-rc",
                "constqp",
                "-b:v",
                "0",
                "-highbitdepth",
                "0",
                "-init_qpI",
                &q,
                "-init_qpP",
                &q,
                "-init_qpB",
                &q,
                "-filter:v",
                &filter,
            ]
            .map(str::to_owned)
            .to_vec();
            assert!(matches(profile, &args));
            assert!(!matches(wrong, &args));
            for (flag, value) in [
                ("-c:0", "av1"),
                ("-init_qpI", "1"),
                ("-init_qpP", "1"),
                ("-init_qpB", "1"),
                ("-highbitdepth", "1"),
            ] {
                let mut altered = args.clone();
                let index = altered.iter().position(|arg| arg == flag).unwrap();
                altered[index + 1] = value.into();
                assert!(!matches(profile, &altered));
            }
            let mut duplicated = args.clone();
            duplicated.extend(["-init_qpP", &q].map(str::to_owned));
            assert!(!matches(profile, &duplicated));
            let suffix = format!("-qindex-{q}");
            assert!(profile.invocation_id().ends_with(suffix.as_str()));
            assert_ne!(profile.invocation_id(), wrong.invocation_id());
            assert_av1_marker(profile);
        }
    }
}

#[cfg(test)]
fn assert_av1_marker(profile: NativeNvencProfile) {
    use super::{NvidiaReservationIdentity, NvidiaReservationRequest, Scope};
    use nw_domain::avc_export::{NvidiaBinding, NvidiaDeviceId};

    let identity = NvidiaReservationIdentity {
        root_id: "8c93827e-beae-48dd-9b99-0517cccf311a".into(),
        job_id: "6d40f197-f5d1-4c79-8a4c-9b905e36e4d7".into(),
        plan_sha256: "e".repeat(64),
        executable_sha256: [1; 32],
        device: NvidiaBinding {
            device: NvidiaDeviceId::parse("GPU-174da9ba-1922-dc19-0997-122f7926f184").unwrap(),
            driver: "570.00".into(),
            memory_mib: 12282,
        },
        profile,
    };
    let (scope, marker) = NvidiaReservationRequest::Encode(identity)
        .into_record()
        .unwrap();
    assert!(matches!(scope, Scope::Encode { profile: exact, .. } if exact == profile));
    assert!(
        std::str::from_utf8(&marker)
            .unwrap()
            .lines()
            .any(|line| line.strip_prefix("profile=") == Some(profile.invocation_id().as_ref()))
    );
}
