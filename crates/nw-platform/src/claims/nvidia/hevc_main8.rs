//! Validate the fixed native HEVC Main 8-bit encoder and upload filter.

pub(super) fn matches(args: &[String]) -> bool {
    let option = |flag: &str| {
        let mut values = args
            .windows(2)
            .filter_map(|pair| (pair[0] == flag).then_some(pair[1].as_str()));
        let value = values.next()?;
        values.next().is_none().then_some(value)
    };
    [
        ("-c:v", "hevc_nvenc"),
        ("-profile:v", "main"),
        ("-pix_fmt", "cuda"),
        ("-rc", "constqp"),
        ("-qp", "18"),
        ("-init_hw_device", "cuda=qualified:0"),
        ("-filter_hw_device", "qualified"),
    ]
    .into_iter()
    .all(|(flag, value)| option(flag) == Some(value))
        && matches!(
            option("-filter:v"),
            Some("format=nv12,hwupload" | "hflip,setsar=1/1:max=65535,format=nv12,hwupload")
        )
}

#[cfg(test)]
pub(super) fn reviewed_cases() {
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
    assert!(matches(&args));
    args[15] = "hflip,setsar=1/1:max=65535,format=nv12,hwupload".into();
    assert!(matches(&args));
    for (index, disallowed) in [
        (1, "libx265"),
        (3, "main10"),
        (9, "20"),
        (15, "format=p010le,hwupload"),
    ] {
        let mut tampered = args.clone();
        tampered[index] = disallowed.into();
        assert!(!matches(&tampered));
    }
    args.extend(["-c:v", "libx265"].map(str::to_owned));
    assert!(!matches(&args));
}
