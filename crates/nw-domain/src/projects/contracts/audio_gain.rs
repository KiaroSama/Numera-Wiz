//! Entity projections for tracks and occurrences with committed nonzero audio gain.
use super::*;
use crate::projects::{
    MAX_TRACK_GAIN_CENTIDB, MIN_TRACK_GAIN_CENTIDB,
    clip_gain::{MAX_CLIP_GAIN_CENTIDB, MIN_CLIP_GAIN_CENTIDB},
};

pub(super) fn definitions(defs: &mut Map<String, Value>) {
    let mut track = extend(
        defs["TrackEntity"].clone(),
        [(
            "gain_centidb",
            json!({"type":"integer","minimum":MIN_TRACK_GAIN_CENTIDB,
                "maximum":MAX_TRACK_GAIN_CENTIDB,"not":{"const":0}}),
        )],
    );
    track["properties"]["kind"] = json!({"const":"audio"});
    track["properties"]["kind_version"] = json!({"const":2});
    defs.insert("GainedTrackEntity".into(), track);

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
