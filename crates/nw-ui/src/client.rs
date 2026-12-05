//! Presentation depends on this client port, never on the engine or store.
use nw_domain::commands::{Request, Response};
pub use nw_domain::download::InlineDocument;

pub type DocumentReply = Box<dyn FnOnce(Result<String, String>) + Send>;
pub type SaveReply = Box<dyn FnOnce(Result<nw_domain::download::SaveReceipt, String>) + Send>;
pub type Reply = Box<dyn FnOnce(Result<Response, String>) + Send>;
pub trait CommandClient: Send + Sync {
    fn choose_media(&self, reply: Reply);
    fn choose_caption_file(&self, reply: DocumentReply) {
        reply(Err(
            "Caption file selection is unavailable in this client".into()
        ));
    }
    #[cfg(target_arch = "wasm32")]
    fn upload_dropped(&self, file: web_sys::File, reply: Reply);
    #[cfg(target_arch = "wasm32")]
    fn open_browser_playback(
        &self,
        segment: nw_domain::preview::SegmentPlayback,
        label: &'static str,
        program_resolution: Option<nw_domain::preview::ProgramPreviewResolution>,
    );
    #[cfg(target_arch = "wasm32")]
    fn open_browser_program(&self, request: nw_domain::preview::ProgramPlaybackRequest);
    #[cfg(target_arch = "wasm32")]
    fn close_browser_playback(&self);
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_native_picture(&self) -> bool {
        false
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn supports_retained_program(&self) -> bool {
        false
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn play_retained_program(
        &self,
        _capture: Request,
        _frame_rate: nw_domain::time::Rational,
        _audio: bool,
        _mailbox: crate::NativePictureMailbox,
        _ctx: eframe::egui::Context,
    ) {
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn play_native_picture(
        &self,
        _request: nw_domain::preview::native_wire::OpenRequest,
        _mailbox: crate::NativePictureMailbox,
        _ctx: eframe::egui::Context,
    ) {
    }
    fn save_artifact(
        &self,
        manifest: nw_domain::artifacts::ArtifactManifest,
        destination: Option<String>,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: SaveReply,
    );
    fn save_inline_document(&self, _document: InlineDocument, reply: DocumentReply) {
        reply(Err("Document saving is unavailable in this client".into()));
    }
    fn save_source_preview(
        &self,
        _capture: Request,
        _source_sha256: String,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: DocumentReply,
    ) {
        drop(nw_domain::download::SaveSession(control));
        reply(Err(
            "Source preview saving is unavailable in this client".into()
        ));
    }
    fn save_program_preview(
        &self,
        _capture: Request,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: DocumentReply,
    ) {
        drop(nw_domain::download::SaveSession(control));
        reply(Err(
            "Program preview saving is unavailable in this client".into()
        ));
    }
    fn supports_native_owner_access(&self) -> bool {
        false
    }
    fn deliver_credential_file(&self, _request: Request, reply: Reply) {
        reply(Err(
            "Private credential delivery is unavailable in this client".into(),
        ));
    }
    fn can_select_owner_nvdec(&self) -> bool {
        false
    }
    fn send(&self, request: Request, reply: Reply);
}
