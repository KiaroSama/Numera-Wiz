//! Hold one real accepted reply until its own MCP request token is cancelled.
use nw_domain::commands::Response;
use rmcp::{RoleServer, model::RequestId, service::RequestContext};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::oneshot;

pub(crate) struct AcceptedReplyProbe {
    canonical_id: String,
    accepted: Mutex<Option<oneshot::Sender<ObservedAcceptance>>>,
    cancelled: Mutex<Option<oneshot::Sender<RequestId>>>,
}

#[cfg_attr(not(feature = "embedded-web"), expect(dead_code))]
pub(crate) struct ObservedAcceptance {
    pub(crate) protocol_id: RequestId,
    pub(crate) response: Response,
}

impl AcceptedReplyProbe {
    #[cfg_attr(not(feature = "embedded-web"), expect(dead_code))]
    pub(crate) fn new(
        canonical_id: String,
    ) -> (
        Arc<Self>,
        oneshot::Receiver<ObservedAcceptance>,
        oneshot::Receiver<RequestId>,
    ) {
        let (accepted, observed) = oneshot::channel();
        let (cancelled, retired) = oneshot::channel();
        let probe = Self {
            canonical_id,
            accepted: Mutex::new(Some(accepted)),
            cancelled: Mutex::new(Some(cancelled)),
        };
        (Arc::new(probe), observed, retired)
    }

    pub(super) async fn observe(&self, context: &RequestContext<RoleServer>, response: &Response) {
        if response.request_id != self.canonical_id {
            return;
        }
        assert!(
            !context.ct.is_cancelled(),
            "The actual accepted reply must precede cancellation"
        );
        self.accepted
            .lock()
            .unwrap()
            .take()
            .unwrap()
            .send(ObservedAcceptance {
                protocol_id: context.id.clone(),
                response: response.clone(),
            })
            .unwrap_or_else(|_| panic!("The acceptance observer was dropped"));
        assert!(response.ok && response.receipt_id.is_some());
        tokio::time::timeout(Duration::from_secs(15), context.ct.cancelled())
            .await
            .expect("The original MCP request token did not receive cancellation");
        self.cancelled
            .lock()
            .unwrap()
            .take()
            .unwrap()
            .send(context.id.clone())
            .expect("The cancellation observer was dropped");
    }
}
