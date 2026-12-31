//! Keep one private credential delivery alive through native window shutdown.

use crate::{access::credential_file, client::NativeClient};
use nw_domain::{
    DomainError,
    commands::{Request, Response},
};
use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
};
use tokio::{runtime::Handle, task::JoinHandle};
use tokio_util::sync::CancellationToken;

pub(crate) type Reply = Box<dyn FnOnce(std::result::Result<Response, String>) + Send>;

#[derive(Default)]
pub(crate) struct Delivery(Mutex<Option<JoinHandle<()>>>);

pub(super) fn denied(request: &Request) -> Response {
    Response::error(
        &request.request_id,
        DomainError::new(
            "PERMISSION_DENIED",
            "Use private file delivery as the native owner",
        ),
    )
}

impl Delivery {
    pub(crate) fn start(
        &self,
        runtime: &Handle,
        client: NativeClient,
        request: Request,
        output: Option<PathBuf>,
        reply: Reply,
    ) {
        if client.profile.is_some() || !credential_file::is_issue(&request.command.id) {
            reply(Ok(denied(&request)));
            return;
        }
        let Some(output) = output else {
            reply(Ok(Response::error(
                &request.request_id,
                DomainError::new(
                    "CANCELLED",
                    "Credential file selection cancelled before issuance",
                ),
            )));
            return;
        };
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_some_and(|running| !running.is_finished()) {
            drop(slot);
            reply(Ok(Response::error(
                &request.request_id,
                DomainError::new(
                    "OWNER_BUSY",
                    "A private credential delivery is still running",
                ),
            )));
            return;
        }
        *slot = Some(runtime.spawn(async move {
            // Keep the result until the shared writer publishes or compensates.
            let result =
                credential_file::deliver(&client, &request, &output, &CancellationToken::new())
                    .await
                    .map_err(|_| "Credential file delivery could not be confirmed".into());
            reply(result);
        }));
    }

    pub(crate) async fn finish(&self) {
        let task = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(task) = task
            && task.await.is_err()
        {
            tracing::error!("Private credential delivery task could not be joined");
        }
    }
}
