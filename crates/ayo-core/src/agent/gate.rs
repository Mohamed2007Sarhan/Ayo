//! Confirmation gate: destructive actions run only after an explicit decision from the *user*.
//!
//! Approvals are bound to a single request id, can be given once, expire after a timeout
//! (treated as "deny"), and are only resolvable from the UI side (`ChannelGate::resolve`),
//! never from model output.
use async_trait::async_trait;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ConfirmationRequest {
    pub id: String,
    pub tool: String,
    /// Human-readable description built from the *resolved* paths that will actually be touched.
    pub summary: String,
    pub paths: Vec<String>,
}

#[async_trait]
pub trait ConfirmationGate: Send + Sync {
    /// Returns true only on an explicit approval.
    async fn confirm(&self, req: ConfirmationRequest, cancel: &CancellationToken) -> bool;
}

/// Denies everything (safe default when no UI is attached).
pub struct DenyAllGate;

#[async_trait]
impl ConfirmationGate for DenyAllGate {
    async fn confirm(&self, _: ConfirmationRequest, _: &CancellationToken) -> bool { false }
}

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>;

pub struct ChannelGate {
    tx: mpsc::UnboundedSender<ConfirmationRequest>,
    pending: Pending,
    timeout: Duration,
}

impl ChannelGate {
    /// Returns the gate and the receiver the UI listens on for new confirmation requests.
    pub fn new(timeout: Duration) -> (Self, mpsc::UnboundedReceiver<ConfirmationRequest>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx, pending: Arc::new(Mutex::new(HashMap::new())), timeout }, rx)
    }

    /// Called by the UI. Returns false if the id is unknown, already answered, or expired.
    pub fn resolve(&self, id: &str, approve: bool) -> bool {
        let tx = self.pending.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
        match tx { Some(tx) => tx.send(approve).is_ok(), None => false }
    }

    pub fn pending_count(&self) -> usize { self.pending.lock().unwrap_or_else(|p| p.into_inner()).len() }
}

#[async_trait]
impl ConfirmationGate for ChannelGate {
    async fn confirm(&self, req: ConfirmationRequest, cancel: &CancellationToken) -> bool {
        let (otx, orx) = oneshot::channel();
        let id = req.id.clone();
        self.pending.lock().unwrap_or_else(|p| p.into_inner()).insert(id.clone(), otx);
        if self.tx.send(req).is_err() {
            self.pending.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
            return false; // nobody is listening: deny
        }
        let decision = tokio::select! {
            biased;
            _ = cancel.cancelled() => false,
            _ = tokio::time::sleep(self.timeout) => false,
            r = orx => r.unwrap_or(false),
        };
        self.pending.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
        decision
    }
}
