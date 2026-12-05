//! Collect each hosted media fixture outcome under its independent task owner.
use super::*;

use super::{
    avc_case::cpu_avc_export,
    caption_case::caption_burn,
    edit_cases::{multirange_audio_edits, packet_join, variable_picture_retime},
};

pub(super) struct MediaEvidence {
    pub(super) caption_facts: Option<Value>,
    pub(super) sample_edit_facts: Option<Value>,
    pub(super) join_facts: Option<Value>,
    pub(super) retime_facts: Option<Value>,
    pub(super) avc_facts: Option<Value>,
    pub(super) signaling_facts: Option<Value>,
    pub(super) blur_facts: Option<Value>,
    pub(super) cover_facts: Option<Value>,
    pub(super) sheet_facts: Option<Value>,
    pub(super) cover_add_facts: Option<Value>,
    pub(super) mp4_cover_add_facts: Option<Value>,
    pub(super) cover_edit_facts: Option<Value>,
    pub(super) media_fixture_results: BTreeMap<&'static str, bool>,
}

async fn run_media_fixture<Fut>(
    parent: &Path,
    name: &str,
    exercise: impl FnOnce(PathBuf) -> Fut + Send + 'static,
) -> Option<Value>
where
    Fut: Future<Output = Value> + Send + 'static,
{
    let parent = parent.to_owned();
    match tokio::spawn(async move { exercise(parent).await }).await {
        Ok(proof) => Some(proof),
        Err(_) => {
            eprintln!("Hosted media fixture failed: {name}");
            None
        }
    }
}

pub(super) async fn run(media: &fixture::Media, evidence: &Path) -> MediaEvidence {
    let parent = media.directory.path();
    let caption_facts = run_media_fixture(parent, "caption burn", |path| async move {
        caption_burn(&path).await
    })
    .await;
    let sample_edit_facts = run_media_fixture(parent, "PCM range edit", |path| async move {
        multirange_audio_edits(&path).await
    })
    .await;
    let join_facts = run_media_fixture(parent, "packet join", |path| async move {
        packet_join(&path).await
    })
    .await;
    let retime_facts = run_media_fixture(parent, "variable-rate retime", |path| async move {
        variable_picture_retime(&path).await
    })
    .await;
    let avc_facts = run_media_fixture(parent, "CPU AVC export", |path| async move {
        cpu_avc_export(&path).await
    })
    .await;
    let signaling_facts = run_media_fixture(parent, "AVC range signaling", |path| async move {
        video_signaling::journey(&path).await
    })
    .await;
    let blur_facts = run_media_fixture(parent, "ordered clip box blur", |path| async move {
        box_blur::journey(&path).await
    })
    .await;
    let cover_facts = run_media_fixture(parent, "original attached pictures", |path| async move {
        cover_extract::journey(&path).await
    })
    .await;
    let sheet_facts = run_media_fixture(parent, "exact source contact sheet", |path| async move {
        contact_sheet::journey(&path).await
    })
    .await;
    let cover_add_facts = run_media_fixture(parent, "add Matroska cover", |path| async move {
        cover_add::journey(&path).await
    })
    .await;
    let mp4_cover_add_facts = run_media_fixture(parent, "add MP4 cover", |path| async move {
        cover_add::mp4::journey(&path).await
    })
    .await;
    let cover_edit_facts = if cover_add_facts.is_some() {
        run_media_fixture(parent, "edit trailing Matroska cover", |path| async move {
            cover_edit::journey(&path).await
        })
        .await
    } else {
        None
    };
    let cases = [
        ("source_contact_sheet", &sheet_facts),
        ("matroska_cover_extract", &cover_facts),
        ("matroska_cover_add", &cover_add_facts),
        ("mp4_cover_add", &mp4_cover_add_facts),
        ("matroska_cover_edit", &cover_edit_facts),
        ("ordered_clip_box_blur", &blur_facts),
        ("avc_range_signal_only", &signaling_facts),
        ("caption_burn", &caption_facts),
        ("sample_edit", &sample_edit_facts),
        ("packet_join", &join_facts),
        ("picture_retime", &retime_facts),
        ("cpu_avc_export", &avc_facts),
    ];
    let media_fixture_results: BTreeMap<_, _> = cases
        .iter()
        .map(|(name, facts)| (*name, facts.is_some()))
        .collect();
    std::fs::write(
        evidence.join("independent-media-cases.json"),
        serde_json::to_vec_pretty(&media_fixture_results).unwrap(),
    )
    .unwrap();
    MediaEvidence {
        caption_facts,
        sample_edit_facts,
        join_facts,
        retime_facts,
        avc_facts,
        signaling_facts,
        blur_facts,
        cover_facts,
        sheet_facts,
        cover_add_facts,
        mp4_cover_add_facts,
        cover_edit_facts,
        media_fixture_results,
    }
}
