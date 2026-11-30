// capability/icon.rs — the plugin's own icon (the `icons` capability kind).
//!
//! Like the .NET SDK: the icon is the file `manifest.json` names in `icon`, read once at
//! start. The plugin declares the `icons` kind at local id `icon` only when that file is
//! usable; `describe` reports its media type, size and content hash, and the bytes go to
//! the host over the `asset.*` pipeline (kind `icon`) each time a session opens.

use deck_core::Context;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Component, Path};

use crate::capability::actions::CancelToken;
use crate::capability::{Capability, parse_op};
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, to_data,
};
use crate::md_protocol::{MdClient, asset_kinds};

pub(crate) const KIND: &str = "icons";
const LOCAL_ID: &str = "icon";
const VERSION: i32 = 1;
/// `ProtocolLimits.MaxAssetBytes`.
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// The icon file, read and hashed once.
#[derive(Debug)]
pub(crate) struct PluginIcon {
    bytes: Vec<u8>,
    media_type: &'static str,
    content_hash: String,
}

/// The part of `manifest.json` this reads.
#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    icon: Option<String>,
}

impl PluginIcon {
    /// The icon `manifest.json` in `dir` names, if it is usable. A problem is logged and
    /// means no icon: the plugin still runs, Macro Deck shows its default.
    pub(crate) fn from_manifest(dir: &Path) -> Option<Self> {
        let manifest = std::fs::read_to_string(dir.join("manifest.json")).ok()?;
        let manifest: Manifest = match serde_json::from_str(&manifest) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("manifest.json is unreadable, no plugin icon: {e}");
                return None;
            }
        };
        let name = manifest.icon.filter(|i| !i.is_empty())?;
        let Some(media_type) = media_type(&name) else {
            tracing::warn!(icon = %name, "the manifest's icon is not svg, png, jpg or webp");
            return None;
        };
        if !Path::new(&name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            tracing::warn!(icon = %name, "the manifest's icon must be a path inside the plugin");
            return None;
        }
        let bytes = match std::fs::read(dir.join(&name)) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(icon = %name, "the manifest's icon could not be read: {e}");
                return None;
            }
        };
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            tracing::warn!(icon = %name, len = bytes.len(), "the manifest's icon is empty or over 8 MiB");
            return None;
        }
        Some(Self::new(bytes, media_type))
    }

    fn new(bytes: Vec<u8>, media_type: &'static str) -> Self {
        let content_hash = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Self {
            bytes,
            media_type,
            content_hash,
        }
    }

    /// Send the bytes to the host (a session just opened). Blocks until the host took
    /// them; call it from a thread of its own.
    pub(crate) fn upload(&self, client: &MdClient) {
        match client.upload_asset(asset_kinds::ICON, self.media_type, &self.bytes) {
            Ok(hash) if hash == self.content_hash => tracing::debug!("plugin icon uploaded"),
            Ok(_) => tracing::warn!("plugin icon uploaded under another hash"),
            // The session dropped mid-upload; the next one uploads again.
            Err(e) if e.code == crate::md_protocol::wire::codes::CANCELLED => {
                tracing::debug!("plugin icon upload cut off: {e}")
            }
            Err(e) => tracing::warn!("plugin icon upload failed: {e}"),
        }
    }
}

/// The media type an icon's extension implies (`IconMediaTypes`).
fn media_type(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => return None,
    })
}

/// One `icons/<operation>` call; `describe` is the only one.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase")]
enum IconOp {
    Describe,
    #[serde(other)]
    Unsupported,
}

/// `IconsDescribePayload`: what to expect over `asset.*`, never the bytes.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IconsDescribe<'a> {
    mime_type: &'a str,
    byte_length: usize,
    content_hash: &'a str,
}

impl Capability for PluginIcon {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        vec![DeclaredCapability {
            kind: KIND.into(),
            local_id: LOCAL_ID.into(),
            version_range: VersionRange {
                minimum: VERSION,
                maximum: VERSION,
            },
            display_name: None,
        }]
    }

    fn invoke(
        &self,
        _cx: &Context,
        _id: &str,
        call: &CapabilityInvoke,
        _cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        // `describe` ignores the local id: the host asks with a placeholder.
        match parse_op(KIND, call)? {
            IconOp::Describe => Ok(to_data(&IconsDescribe {
                mime_type: self.media_type,
                byte_length: self.bytes.len(),
                content_hash: &self.content_hash,
            })),
            IconOp::Unsupported => Err(ProtocolError::unsupported(KIND, &call.operation)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_manifest_icon() {
        let dir = std::env::temp_dir().join(format!("md-icon-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("img")).unwrap();
        let write_manifest = |icon: &str| {
            std::fs::write(dir.join("manifest.json"), format!(r#"{{"icon":"{icon}"}}"#))
        };

        std::fs::write(dir.join("img/logo.PNG"), b"png bytes").unwrap();
        write_manifest("img/logo.PNG").unwrap();
        let icon = PluginIcon::from_manifest(&dir).expect("an icon");
        assert_eq!(icon.media_type, "image/png", "the extension, in any case");
        assert_eq!(icon.content_hash.len(), 64);

        for bad in ["img/logo.bmp", "../logo.png", "missing.svg"] {
            write_manifest(bad).unwrap();
            assert!(PluginIcon::from_manifest(&dir).is_none(), "{bad}");
        }
        std::fs::write(dir.join("manifest.json"), "{}").unwrap();
        assert!(PluginIcon::from_manifest(&dir).is_none(), "no icon named");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn describe_names_what_the_upload_carries() {
        let icon = PluginIcon::new(b"<svg/>".to_vec(), "image/svg+xml");
        let call = CapabilityInvoke {
            kind: KIND.into(),
            local_id: "*".into(),
            operation: "describe".into(),
            arguments: None,
        };
        let cx = {
            use deck_core::{CoreMsg, Extensions};
            let (tx, _rx) = crossbeam_channel::unbounded::<CoreMsg>();
            Context::new(
                "t",
                Extensions::new(),
                std::sync::Arc::new(deck_core::ChannelBus::new(tx)),
                std::sync::Arc::new(()),
            )
        };
        let d = icon
            .invoke(&cx, "i", &call, &CancelToken::default())
            .unwrap();
        assert_eq!(d["mimeType"], "image/svg+xml");
        assert_eq!(d["byteLength"], 6);
        assert_eq!(d["contentHash"], icon.content_hash.as_str());
        assert_eq!(icon.declared(&cx)[0].local_id, "icon");
    }
}
