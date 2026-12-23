//! Verify durable replacement plan decoding with captured original stream indices.
use super::{Plan, decode, digest, digest_value};
use crate::{
    cover_add::Cover,
    cover_edit::Edit,
    cover_extract::ImageFormat,
    mux::{Stream, StreamKind},
    records::{NativeObjectIdentity, NativeObjectKind},
};
use serde_json::json;

fn video(index: u32, codec: &str) -> Stream {
    Stream {
        index,
        kind: StreamKind::Video,
        codec: codec.into(),
        tags: Default::default(),
        dispositions: Default::default(),
    }
}

pub(super) fn check(mut plan: Plan) {
    plan.source.id = "00000000-0000-4000-8000-000000000001".into();
    let mut attached = video(1, "png");
    attached.dispositions.insert("attached_pic".into());
    plan.source.probe.streams = vec![video(0, "ffv1"), attached];

    let mut source = plan.source.clone();
    source.id = "00000000-0000-4000-8000-000000000002".into();
    source.identity.path = "/media/replacement.jpg".into();
    source.source_object = Some(NativeObjectIdentity {
        schema_version: 1,
        kind: NativeObjectKind::UnixDeviceInode,
        volume: "10".into(),
        object: "20".into(),
        created_ns: Some("30".into()),
    });
    source.probe.format = "jpeg_pipe".into();
    source.probe.streams = vec![video(0, "mjpeg")];
    let details = json!({"codec_name":"mjpeg","width":32,"height":32});
    source.probe.stream_details.insert(0, details.clone());
    let edit = Edit::Replace {
        stream_index: 1,
        image: Box::new(Cover {
            source,
            format: ImageFormat::Jpeg,
        }),
    };
    plan.resolution = edit.resolve(&plan.source, &plan.output).unwrap();
    plan.cover_edit = Some(edit);
    plan.hash = digest(&plan).unwrap();

    let wire = serde_json::to_value(&plan).unwrap();
    assert_eq!(
        wire["cover_edit"]["image"]["source"]["probe"]["stream_details"]["0"],
        details
    );
    let decoded = decode(wire.clone()).unwrap();
    let restored = decoded.cover_to_attach().unwrap();
    assert_eq!(restored.source.probe.stream_details[&0], details);
    assert_eq!(decoded.hash, plan.hash);
    assert_eq!(
        serde_json::to_vec(&decoded).unwrap(),
        serde_json::to_vec(&plan).unwrap()
    );

    let mut tampered = wire;
    tampered["cover_edit"]["image"]["future_semantics"] = true.into();
    tampered["hash"] = digest_value(tampered.clone()).unwrap().into();
    assert_eq!(decode(tampered).unwrap_err().code, "INVALID_PLAN");
}
