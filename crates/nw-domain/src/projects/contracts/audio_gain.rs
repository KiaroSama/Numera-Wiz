//! Entity projection for an occurrence with a committed nonzero audio gain.
use super::*;
use crate::projects::clip_gain::{MAX_CLIP_GAIN_CENTIDB, MIN_CLIP_GAIN_CENTIDB};

pub(super) fn definitions(defs: &mut Map<String, Value>) {
    let mut clip = extend(
        defs["ClipEntity"].clone(),
        [(
            "gain_centidb",
            json!({"type":"integer","minimum":MIN_CLIP_GAIN_CENTIDB,
                "maximum":MAX_CLIP_GAIN_CENTIDB,"not":{"const":0}}),
        )],
    );
    clip["properties"]["kind_version"] = json!({"const":2});
    defs.insert("GainedClipEntity".into(), clip);
}
