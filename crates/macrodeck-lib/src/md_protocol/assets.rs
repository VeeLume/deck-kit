// md_protocol/assets.rs — bytes in both directions: uploading over the `asset.*` pipeline
// and receiving what the host sends over `host.asset.*`.

use super::MdClient;
use super::wire::{
    self, AssetBeginPayload, AssetChunkPayload, AssetCommitPayload, Envelope, HostAssetStep,
    PluginMessage, ProtocolError, codes,
};
use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

impl MdClient {
    /// Upload `bytes` over the `asset.*` pipeline (one acknowledged step at a time, all
    /// within the session's asset-upload timeout) and return the content hash the upload
    /// was announced with.
    pub(crate) fn upload_asset(
        &self,
        kind: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<String, ProtocolError> {
        use base64::{Engine, engine::general_purpose::STANDARD};

        let limits = self.limits();
        if bytes.len() > limits.max_asset_bytes {
            return Err(ProtocolError::new(
                codes::ASSET_TOO_LARGE,
                "The asset exceeds the size limit.",
            ));
        }
        let hash = wire::content_hash(bytes);
        let asset_id = wire::new_id();
        let deadline = Instant::now() + limits.asset_upload;
        // Each step waits for its `asset.ack`; a refused step comes back as an error.
        let step = |message: PluginMessage| -> Result<(), ProtocolError> {
            let left = deadline.saturating_duration_since(Instant::now());
            self.request(Envelope::new(message), left).map(|_| ())
        };

        step(PluginMessage::AssetBegin {
            payload: AssetBeginPayload {
                asset_id: asset_id.clone(),
                kind: kind.to_string(),
                mime_type: mime_type.to_string(),
                total_bytes: bytes.len(),
                content_hash: hash.clone(),
            },
        })?;
        for (index, chunk) in bytes.chunks(limits.max_asset_chunk_bytes).enumerate() {
            step(PluginMessage::AssetChunk {
                payload: AssetChunkPayload {
                    asset_id: asset_id.clone(),
                    index,
                    data: STANDARD.encode(chunk),
                },
            })?;
        }
        step(PluginMessage::AssetCommit {
            payload: AssetCommitPayload { asset_id },
        })?;
        Ok(hash)
    }

    /// Take one `host.asset.*` step and say how to acknowledge it: the asset id, the chunk
    /// index for a chunk, and whether it was accepted. Called by the session thread.
    pub(crate) fn receive_asset(&self, step: HostAssetStep) -> (String, Option<u64>, bool) {
        self.inner.inbound.step(step, &self.limits())
    }

    /// Wait for the transfer the result of a host call named in `transferId`, and take its
    /// bytes. `None` when it failed its checks, the session dropped, or `timeout` passed.
    /// The transfer may already be complete: a finished one is kept until it is claimed.
    pub(crate) fn await_asset(
        &self,
        transfer_id: &str,
        timeout: Duration,
    ) -> Option<ReceivedAsset> {
        self.inner.inbound.claim(transfer_id, timeout)
    }

    /// The session ended: no transfer continues on the next one.
    pub(crate) fn reset_assets(&self) {
        self.inner.inbound.reset();
    }
}

/// Bytes the host sent over `host.asset.*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReceivedAsset {
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// How long a finished transfer waits to be claimed before it is dropped.
const UNCLAIMED_FOR: Duration = Duration::from_secs(120);

/// Transfers the host is sending, and the finished ones until their caller takes them.
#[derive(Default)]
pub(crate) struct Inbound {
    state: Mutex<InboundState>,
    changed: Condvar,
}

#[derive(Default)]
struct InboundState {
    receiving: HashMap<String, Transfer>,
    /// `None`: the transfer failed its size or hash check.
    finished: HashMap<String, (Instant, Option<ReceivedAsset>)>,
    /// Counts session ends, so a waiter does not sit out its timeout across one.
    generation: u64,
}

struct Transfer {
    mime_type: String,
    total_bytes: usize,
    content_hash: String,
    next_index: u64,
    bytes: Vec<u8>,
}

impl Inbound {
    fn step(&self, step: HostAssetStep, limits: &wire::Limits) -> (String, Option<u64>, bool) {
        use base64::{Engine, engine::general_purpose::STANDARD};

        let mut state = self.state.lock().unwrap();
        match step {
            HostAssetStep::Begin(p) => {
                let total = p.total_bytes as usize;
                let ok = !p.asset_id.is_empty()
                    && !p.content_hash.is_empty()
                    && total <= limits.max_asset_bytes;
                if ok {
                    state
                        .finished
                        .retain(|_, (at, _)| at.elapsed() < UNCLAIMED_FOR);
                    state.finished.remove(&p.asset_id);
                    state.receiving.insert(
                        p.asset_id.clone(),
                        Transfer {
                            mime_type: p.mime_type,
                            total_bytes: total,
                            content_hash: p.content_hash,
                            next_index: 0,
                            bytes: Vec::with_capacity(total),
                        },
                    );
                }
                (p.asset_id, None, ok)
            }
            HostAssetStep::Chunk(p) => {
                let data = STANDARD.decode(&p.data).ok();
                let ok = match (state.receiving.get_mut(&p.asset_id), data) {
                    (Some(t), Some(data))
                        if p.index == t.next_index
                            && data.len() <= limits.max_asset_chunk_bytes
                            && t.bytes.len() + data.len() <= t.total_bytes =>
                    {
                        t.bytes.extend_from_slice(&data);
                        t.next_index += 1;
                        true
                    }
                    _ => false,
                };
                (p.asset_id, Some(p.index), ok)
            }
            HostAssetStep::Commit(p) => {
                let Some(t) = state.receiving.remove(&p.asset_id) else {
                    return (p.asset_id, None, false);
                };
                let ok = t.bytes.len() == t.total_bytes
                    && wire::content_hash(&t.bytes) == t.content_hash;
                let asset = ok.then_some(ReceivedAsset {
                    mime_type: t.mime_type,
                    bytes: t.bytes,
                });
                state
                    .finished
                    .insert(p.asset_id.clone(), (Instant::now(), asset));
                self.changed.notify_all();
                (p.asset_id, None, ok)
            }
        }
    }

    fn claim(&self, transfer_id: &str, timeout: Duration) -> Option<ReceivedAsset> {
        let deadline = Instant::now() + timeout;
        let mut state = self.state.lock().unwrap();
        let generation = state.generation;
        loop {
            if let Some((_, asset)) = state.finished.remove(transfer_id) {
                return asset;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || state.generation != generation {
                state.receiving.remove(transfer_id);
                return None;
            }
            state = self.changed.wait_timeout(state, left).unwrap().0;
        }
    }

    fn reset(&self) {
        let mut state = self.state.lock().unwrap();
        state.receiving.clear();
        state.finished.clear();
        state.generation += 1;
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md_protocol::wire::{
        HostAssetBeginPayload, HostAssetChunkPayload, HostAssetCommitPayload, Limits,
    };
    use base64::{Engine, engine::general_purpose::STANDARD};

    fn begin(id: &str, bytes: &[u8]) -> HostAssetStep {
        HostAssetStep::Begin(HostAssetBeginPayload {
            asset_id: id.into(),
            kind: "key-image".into(),
            mime_type: "image/jpeg".into(),
            total_bytes: bytes.len() as u64,
            content_hash: wire::content_hash(bytes),
        })
    }

    fn chunk(id: &str, index: u64, bytes: &[u8]) -> HostAssetStep {
        HostAssetStep::Chunk(HostAssetChunkPayload {
            asset_id: id.into(),
            index,
            data: STANDARD.encode(bytes),
        })
    }

    fn commit(id: &str) -> HostAssetStep {
        HostAssetStep::Commit(HostAssetCommitPayload {
            asset_id: id.into(),
        })
    }

    #[test]
    fn a_transfer_is_kept_until_claimed() {
        let (inbound, limits) = (Inbound::default(), Limits::default());
        let bytes = b"hello world";
        assert_eq!(
            inbound.step(begin("t", bytes), &limits),
            ("t".into(), None, true)
        );
        assert_eq!(
            inbound.step(chunk("t", 0, &bytes[..5]), &limits),
            ("t".into(), Some(0), true)
        );
        assert!(
            !inbound.step(chunk("t", 0, &bytes[5..]), &limits).2,
            "a repeated index is refused"
        );
        assert!(inbound.step(chunk("t", 1, &bytes[5..]), &limits).2);
        assert!(inbound.step(commit("t"), &limits).2);

        let got = inbound.claim("t", Duration::ZERO).expect("the transfer");
        assert_eq!(
            (got.mime_type.as_str(), got.bytes.as_slice()),
            ("image/jpeg", &bytes[..])
        );
        assert!(inbound.claim("t", Duration::ZERO).is_none(), "claimed once");
    }

    #[test]
    fn a_bad_transfer_is_refused() {
        let (inbound, limits) = (Inbound::default(), Limits::default());
        // Too large for the session.
        let HostAssetStep::Begin(mut big) = begin("big", b"x") else {
            unreachable!()
        };
        big.total_bytes = limits.max_asset_bytes as u64 + 1;
        assert!(!inbound.step(HostAssetStep::Begin(big), &limits).2);
        // More bytes than announced.
        inbound.step(begin("t", b"abc"), &limits);
        assert!(!inbound.step(chunk("t", 0, b"abcd"), &limits).2);
        // Fewer bytes than announced: the commit fails and the claim is empty.
        inbound.step(begin("u", b"abc"), &limits);
        inbound.step(chunk("u", 0, b"ab"), &limits);
        assert!(!inbound.step(commit("u"), &limits).2);
        assert!(inbound.claim("u", Duration::ZERO).is_none());
        // A commit or chunk for nothing.
        assert!(!inbound.step(commit("nope"), &limits).2);
        assert!(!inbound.step(chunk("nope", 0, b"a"), &limits).2);
    }

    #[test]
    fn a_waiter_wakes_on_commit_and_on_reset() {
        let inbound = std::sync::Arc::new(Inbound::default());
        let limits = Limits::default();
        let waiter = {
            let inbound = inbound.clone();
            std::thread::spawn(move || inbound.claim("t", Duration::from_secs(5)))
        };
        inbound.step(begin("t", b"abc"), &limits);
        inbound.step(chunk("t", 0, b"abc"), &limits);
        inbound.step(commit("t"), &limits);
        assert_eq!(waiter.join().unwrap().unwrap().bytes, b"abc");

        let waiter = {
            let inbound = inbound.clone();
            std::thread::spawn(move || inbound.claim("gone", Duration::from_secs(5)))
        };
        std::thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        inbound.reset();
        assert!(waiter.join().unwrap().is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
