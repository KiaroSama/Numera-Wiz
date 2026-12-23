//! Load the current principal's keymap after the editor has a coherent project view.
use super::*;
use std::sync::Mutex;

type KeymapReply = Result<nw_domain::commands::Response, String>;

pub(super) struct RetainedRead {
    capture: GroupKey,
    request_id: String,
    started: Instant,
    inbox: Arc<Mutex<Option<KeymapReply>>>,
}

#[derive(Default)]
pub(super) enum RetainedKeymap {
    #[default]
    Unrequested,
    Reading(RetainedRead),
    Loaded,
    Unavailable(String),
}

impl ProjectShortcuts {
    fn poll_retained(&mut self, capture: &GroupKey, ctx: &egui::Context) {
        self.retained = match std::mem::take(&mut self.retained) {
            RetainedKeymap::Reading(read) => {
                if read.capture.project != capture.project
                    || read.capture.generation != capture.generation
                    || read.capture.revision != capture.revision
                    || read.capture.snapshot != capture.snapshot
                {
                    return;
                }
                let reply = read.inbox.lock().ok().and_then(|mut inbox| inbox.take());
                if let Some(reply) = reply {
                    match self.accept_retained(reply, &read.request_id) {
                        Ok(()) => RetainedKeymap::Loaded,
                        Err(message) => RetainedKeymap::Unavailable(message),
                    }
                } else if read.started.elapsed() >= Duration::from_secs(8) {
                    RetainedKeymap::Unavailable(
                        "The owner did not return saved shortcuts. Reload to try again.".into(),
                    )
                } else {
                    ctx.request_repaint_after(
                        Duration::from_secs(8).saturating_sub(read.started.elapsed()),
                    );
                    RetainedKeymap::Reading(read)
                }
            }
            state => state,
        };
    }

    fn accept_retained(&mut self, reply: KeymapReply, request_id: &str) -> Result<(), String> {
        let reply =
            reply.map_err(|_| "Saved shortcuts could not be loaded. Reload to try again.")?;
        if reply.request_id != request_id || reply.receipt_id.is_some() {
            return Err(
                "The owner returned unrelated shortcut settings. Reload to try again.".into(),
            );
        }
        if !reply.ok || reply.error.is_some() {
            return Err(if reply.error.is_some_and(|error| {
                matches!(
                    error.code.as_str(),
                    "PERMISSION_DENIED" | "AUTHENTICATION_REQUIRED"
                )
            }) {
                "The current session cannot read saved shortcuts."
            } else {
                "Saved shortcuts are unavailable. Reload to try again."
            }
            .into());
        }
        self.accept(
            reply
                .result
                .ok_or("Saved shortcuts response has no keymap")?,
            None,
            false,
        )
    }
}

impl WizApp {
    pub(in crate::projects) fn load_retained_project_shortcuts(&mut self, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let capture = &self.projects.group.as_ref().expect("Ready project").key;
        let settings = &mut self.projects.shortcuts;
        settings.poll_retained(capture, ctx);
        if !matches!(settings.retained, RetainedKeymap::Unrequested) {
            return;
        }
        let mut request = Request::query(shortcuts::INSPECT, json!({}));
        request.request_id = format!("{}-shortcut-map-{}", self.session, capture.generation);
        if request.validate().is_err() {
            settings.retained = RetainedKeymap::Unavailable(
                "Saved shortcuts are unavailable. Reload to try again.".into(),
            );
            return;
        }
        let inbox = Arc::new(Mutex::new(None));
        settings.retained = RetainedKeymap::Reading(RetainedRead {
            capture: capture.clone(),
            request_id: request.request_id.clone(),
            started: Instant::now(),
            inbox: inbox.clone(),
        });
        let repaint = ctx.clone();
        self.client.send(
            request,
            Box::new(move |reply| {
                if let Ok(mut slot) = inbox.lock() {
                    *slot = Some(reply);
                }
                repaint.request_repaint();
            }),
        );
        ctx.request_repaint_after(Duration::from_secs(8));
    }
}
