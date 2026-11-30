// md_protocol/assets.rs — uploading bytes over the `asset.*` pipeline.

use super::MdClient;
use super::wire::{
    self, AssetBeginPayload, AssetChunkPayload, AssetCommitPayload, Envelope, PluginMessage,
    ProtocolError, codes,
};
use std::time::Instant;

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
        use sha2::{Digest, Sha256};

        let limits = self.limits();
        if bytes.len() > limits.max_asset_bytes {
            return Err(ProtocolError::new(
                codes::ASSET_TOO_LARGE,
                "The asset exceeds the size limit.",
            ));
        }
        let hash: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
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
}
