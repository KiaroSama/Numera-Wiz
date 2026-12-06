//! Validate each reviewed native HEVC encoder and upload profile.

use nw_domain::avc_export::NativeNvencProfile;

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
        _ => return true,
    };
    let option = |flag: &str| {
        let mut values = args
            .windows(2)
            .filter_map(|pair| (pair[0] == flag).then_some(pair[1].as_str()));
        let value = values.next()?;
        values.next().is_none().then_some(value)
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
    .all(|(flag, value)| option(flag) == Some(value))
        && option("-filter:v").is_some_and(|filter| filter == upload || filter == mirror)
        && (profile != NativeNvencProfile::HevcMain10Cqp18 || uses_held_hevc_decoder(args))
}

fn uses_held_hevc_decoder(args: &[String]) -> bool {
    let Some(input) = args.iter().position(|arg| arg == "-i") else {
        return false;
    };
    let (before, after) = args.split_at(input);
    let mut decoders = before.windows(2).filter_map(|pair| {
        let stream = pair[0].strip_prefix("-c:")?;
        stream.parse::<u32>().ok()?;
        Some((stream, pair[1].as_str()))
    });
    let Some((stream, "hevc")) = decoders.next() else {
        return false;
    };
    let mut maps = after.windows(2).filter(|pair| pair[0] == "-map");
    decoders.next().is_none()
        && after.get(1).is_some_and(|arg| arg == "fd:")
        && !after.iter().skip(1).any(|arg| arg == "-i")
        && maps
            .next()
            .is_some_and(|pair| pair[1].strip_prefix("0:") == Some(stream))
        && maps.next().is_none()
}

#[cfg(test)]
pub(super) fn reviewed_cases() {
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
