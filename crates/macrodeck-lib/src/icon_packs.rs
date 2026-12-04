// icon_packs.rs — the development sync of the plugin's bundled icon packs.
//!
//! An installed plugin's packs come from its package: the host imports what
//! `manifest.json` `bundledIconPacks` names when it installs the plugin. A plugin started
//! by hand (`macrodeck-plugin run`) has no package, so the host only learns its packs when
//! the plugin declares them with `icon-packs/sync-bundled`, as the .NET SDK's
//! `BundledIconPackSync` does:
//!
//! 1. On every connection, read `bundledIconPacks` from the manifest and every pack file.
//!    A pack that cannot be read stops the whole sync: the host removes a key the plugin
//!    leaves out, so a partial set would delete what it holds.
//! 2. Send the complete set (key, content hash, byte length).
//! 3. Upload each archive the host answers in `uploadRequired` (asset kind `icon-pack`)
//!    and send the set again.
//! 4. When the host answers `changed`, rebuild the open UI sessions, which may show icons.
//!
//! On only when `MACRO_DECK_PLUGIN_BUNDLED_ICON_PACKS` is `sync` or `watch` (the CLI sets
//! it for a self-registering run). `watch` also syncs again when the manifest or a pack
//! file changes. The packs are read below `MACRO_DECK_PLUGIN_BUNDLED_ICON_PACKS_ROOT`, or
//! else in the plugin's directory (where its `manifest.json` is: next to the executable
//! or up to two folders above it, see [`crate::launch::plugin_dir`]).

use crossbeam_channel::{Receiver, Sender, bounded};
use deck_core::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::bus::RuntimeMsg;
use crate::capability::ui::UiResource;
use crate::context::MdContextExt;
use crate::md_protocol::wire::{ProtocolError, codes, content_hash};
use crate::md_protocol::{MdClient, asset_kinds, host_ops};

const MODE_VAR: &str = "MACRO_DECK_PLUGIN_BUNDLED_ICON_PACKS";
const ROOT_VAR: &str = "MACRO_DECK_PLUGIN_BUNDLED_ICON_PACKS_ROOT";
const PACK_MEDIA_TYPE: &str = "application/zip";
/// `ProtocolLimits.MaxAssetBytes`: a development sync uploads the archive in one asset.
const MAX_PACK_BYTES: u64 = 8 * 1024 * 1024;
/// How long the files must stay unchanged before `watch` syncs again.
const DEBOUNCE: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncMode {
    Off,
    Sync,
    Watch,
}

impl SyncMode {
    /// `sync` or `watch` (any case); anything else is off.
    fn parse(value: Option<&str>) -> Self {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("sync") => Self::Sync,
            Some("watch") => Self::Watch,
            _ => Self::Off,
        }
    }
}

/// The part of `manifest.json` this reads.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    #[serde(default)]
    bundled_icon_packs: Option<Vec<Option<ManifestPack>>>,
}

#[derive(Deserialize)]
struct ManifestPack {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

/// One declared pack: where the manifest says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    key: String,
    path: String,
    full_path: PathBuf,
}

/// One pack, read and hashed.
#[derive(Debug)]
struct Pack {
    key: String,
    bytes: Vec<u8>,
    content_hash: String,
}

/// `IconPackSyncArguments`.
#[derive(Serialize)]
struct SyncArguments<'a> {
    packs: Vec<PackDeclaration<'a>>,
}

/// `BundledIconPackDeclarationDto`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PackDeclaration<'a> {
    key: &'a str,
    content_hash: &'a str,
    byte_length: usize,
}

/// `IconPackSyncResult`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SyncResult {
    upload_required: Vec<String>,
    changed: bool,
}

/// `path` is relative, uses `/`, and stays inside the plugin (`IsSafeRelativeIconPath`).
fn is_safe_relative_path(path: &str) -> bool {
    if path.trim().is_empty()
        || path.contains('\\')
        || path.starts_with('/')
        || Path::new(path).is_absolute()
        || path.contains(':')
    {
        return false;
    }
    let mut segments = path.split('/').filter(|s| !s.is_empty()).peekable();
    segments.peek().is_some() && segments.all(|s| s != "..")
}

/// The packs the manifest in `root` declares, or why there is nothing to sync.
fn read_entries(root: &Path) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(root.join("manifest.json"))
        .map_err(|e| format!("manifest.json could not be read: {e}"))?;
    let manifest: Manifest =
        serde_json::from_str(&text).map_err(|e| format!("manifest.json is unreadable: {e}"))?;
    let mut entries = Vec::new();
    for pack in manifest.bundled_icon_packs.unwrap_or_default() {
        let (key, path) = match pack {
            Some(ManifestPack {
                key: Some(key),
                path: Some(path),
            }) if !key.trim().is_empty() && is_safe_relative_path(&path) => (key, path),
            other => {
                let path = other.and_then(|p| p.path).unwrap_or_default();
                return Err(format!(
                    "the manifest declares a bundled icon pack without a key or with an unsafe path '{path}'"
                ));
            }
        };
        let full_path = path
            .split('/')
            .filter(|s| !s.is_empty())
            .fold(root.to_path_buf(), |dir, s| dir.join(s));
        entries.push(Entry {
            key,
            path,
            full_path,
        });
    }
    Ok(entries)
}

/// Every pack, or why one of them cannot be sent.
fn load_packs(entries: &[Entry]) -> Result<Vec<Pack>, String> {
    entries
        .iter()
        .map(|entry| {
            let (key, path) = (&entry.key, &entry.path);
            let meta = std::fs::metadata(&entry.full_path).map_err(|_| {
                format!("the bundled icon pack '{key}' at '{path}' does not exist")
            })?;
            if meta.len() > MAX_PACK_BYTES {
                return Err(format!(
                    "the bundled icon pack '{key}' at '{path}' is {} bytes, over the {MAX_PACK_BYTES} \
                     byte limit of a development sync; install the built plugin instead",
                    meta.len()
                ));
            }
            let bytes = std::fs::read(&entry.full_path).map_err(|e| {
                format!("the bundled icon pack '{key}' at '{path}' could not be read: {e}")
            })?;
            Ok(Pack {
                key: entry.key.clone(),
                content_hash: content_hash(&bytes),
                bytes,
            })
        })
        .collect()
}

/// Where the manifest that declares the packs is: `MACRO_DECK_PLUGIN_BUNDLED_ICON_PACKS_ROOT`
/// for a run that sets it, else the plugin's directory.
fn packs_root() -> Option<PathBuf> {
    std::env::var(ROOT_VAR)
        .ok()
        .filter(|r| !r.is_empty())
        .map(PathBuf::from)
        .or_else(crate::launch::plugin_dir)
}

/// The file of the plugin's own bundled icon pack `key`, as `manifest.json`
/// `bundledIconPacks` declares it (relative to the manifest), if the manifest declares it
/// and the file exists. Read the pack's pictures from there, for icons the plugin draws
/// itself.
pub fn bundled_icon_pack_path(key: &str) -> Option<PathBuf> {
    bundled_icon_pack_path_in(&packs_root()?, key)
}

fn bundled_icon_pack_path_in(root: &Path, key: &str) -> Option<PathBuf> {
    let entries = read_entries(root).ok()?;
    let entry = entries.into_iter().find(|e| e.key == key)?;
    entry.full_path.is_file().then_some(entry.full_path)
}

// ---- reading the library: `get-icon-resource`, `get-icon` ----------------------------

/// `GetIconResourceArguments`.
#[derive(Serialize)]
struct GetIconResourceArguments<'a> {
    key: &'a str,
    name: &'a str,
}

/// `GetIconArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GetIconArguments<'a> {
    icon_id: &'a str,
}

/// The handle of a lookup, `None` for "no such icon" (`not_found`).
fn handle_of(
    reply: Result<serde_json::Value, ProtocolError>,
    not_found: &str,
) -> Result<Option<UiResource>, ProtocolError> {
    match reply {
        Ok(data) => serde_json::from_value(data).map(Some).map_err(|e| {
            ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("not a UI resource handle: {e}"),
            )
        }),
        Err(e) if e.code == not_found => Ok(None),
        Err(e) => Err(e),
    }
}

impl MdClient {
    /// A UI resource handle for the icon `name` of the plugin's own bundled pack `key`
    /// (`icon-packs/get-icon-resource`): show it with `UiNode::image`, no upload and no
    /// quota. `None` when the pack or icon is unknown (`PLUGIN_ICON_NOT_FOUND`). Blocks.
    ///
    /// [`UiResource::icon_id`] reads the icon's id in Macro Deck's library from it: what an
    /// [`icon`](crate::Param::icon) parameter holds when the user picked that icon.
    pub fn plugin_icon_resource(
        &self,
        key: &str,
        name: &str,
    ) -> Result<Option<UiResource>, ProtocolError> {
        let args = GetIconResourceArguments { key, name };
        let reply = self.invoke_op(host_ops::ICON_PACKS_GET_ICON_RESOURCE, Some(args));
        handle_of(reply, codes::PLUGIN_ICON_NOT_FOUND)
    }

    /// A UI resource handle for any installed icon, by its id in Macro Deck's library
    /// (`icon-packs/get-icon`), such as the `reference` of an `icon-pack`
    /// [`IconRef`](crate::IconRef). `None` when no installed pack holds it
    /// (`ICON_NOT_FOUND`). Blocks.
    pub fn icon_resource(&self, icon_id: &str) -> Result<Option<UiResource>, ProtocolError> {
        let args = GetIconArguments { icon_id };
        let reply = self.invoke_op(host_ops::ICON_PACKS_GET_ICON, Some(args));
        handle_of(reply, codes::ICON_NOT_FOUND)
    }
}

const ICON_RESOURCE_PREFIX: &str = "app.macro-deck.plugin-icon.";

impl UiResource {
    /// The id in Macro Deck's icon library of the icon behind a handle from
    /// [`MdClient::plugin_icon_resource`] or [`MdClient::icon_resource`]; `None` for any
    /// other resource.
    ///
    /// The host builds these resource ids as `app.macro-deck.plugin-icon.<id>`, with `.a`
    /// for an icon that has appearances (`PluginIconReferences.ResourceId`). The protocol
    /// documents the id as opaque, so this reads the host's current format: it can change
    /// with a Macro Deck version.
    ///
    /// With it a plugin maps a picked `icon-pack` reference back to an icon of its own pack
    /// (ask once per name, keep the map) and reads the pixels from its pack file.
    pub fn icon_id(&self) -> Option<&str> {
        let rest = self.resource_id.strip_prefix(ICON_RESOURCE_PREFIX)?;
        let id = rest.strip_suffix(".a").unwrap_or(rest);
        is_guid(id).then_some(id)
    }
}

/// `8-4-4-4-12` hex digits.
fn is_guid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// What one sync talks to: the host, or a fake in tests.
trait SyncHost {
    fn sync_bundled(&self, packs: &[Pack]) -> Result<SyncResult, ProtocolError>;
    fn upload(&self, bytes: &[u8]) -> Result<(), ProtocolError>;
}

impl SyncHost for MdClient {
    fn sync_bundled(&self, packs: &[Pack]) -> Result<SyncResult, ProtocolError> {
        let arguments = SyncArguments {
            packs: packs
                .iter()
                .map(|p| PackDeclaration {
                    key: &p.key,
                    content_hash: &p.content_hash,
                    byte_length: p.bytes.len(),
                })
                .collect(),
        };
        let data = self.invoke_op(host_ops::ICON_PACKS_SYNC_BUNDLED, Some(arguments))?;
        Ok(serde_json::from_value(data).unwrap_or_default())
    }

    fn upload(&self, bytes: &[u8]) -> Result<(), ProtocolError> {
        self.upload_asset(asset_kinds::ICON_PACK, PACK_MEDIA_TYPE, bytes)
            .map(|_| ())
    }
}

/// How one sync ended.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The host holds the declared set; `changed` when it added, replaced or removed one.
    Synced { changed: bool },
    /// The host has no development sync: stop asking for this run.
    Unsupported,
    /// Nothing changed on the host; try again with the next connection or file change.
    Failed,
}

/// Declare `packs`, upload what the host lacks and declare them again.
fn sync_once(host: &dyn SyncHost, packs: &[Pack]) -> Outcome {
    let attempt = || -> Result<Outcome, ProtocolError> {
        let mut result = host.sync_bundled(packs)?;
        if !result.upload_required.is_empty() {
            let mut uploaded: Vec<&str> = Vec::new();
            for hash in &result.upload_required {
                if uploaded.contains(&hash.as_str()) {
                    continue;
                }
                if let Some(pack) = packs.iter().find(|p| &p.content_hash == hash) {
                    host.upload(&pack.bytes)?;
                    uploaded.push(&pack.content_hash);
                }
            }
            result = host.sync_bundled(packs)?;
            if !result.upload_required.is_empty() {
                tracing::warn!(
                    "bundled icon packs not synced: the host still asks for archives after they were uploaded"
                );
                return Ok(Outcome::Failed);
            }
        }
        tracing::info!(
            count = packs.len(),
            changed = result.changed,
            "bundled icon packs synced"
        );
        Ok(Outcome::Synced {
            changed: result.changed,
        })
    };
    match attempt() {
        Ok(outcome) => outcome,
        Err(e) if e.code == codes::CAPABILITY_UNSUPPORTED => {
            if !packs.is_empty() {
                tracing::warn!(
                    "this Macro Deck does not sync a development plugin's bundled icon packs: {}",
                    e.message
                );
            }
            Outcome::Unsupported
        }
        // The connection dropped mid-sync; the next one syncs again.
        Err(e) if e.code == codes::CANCELLED => {
            tracing::debug!("bundled icon pack sync cut off: {e}");
            Outcome::Failed
        }
        Err(e) => {
            tracing::warn!("bundled icon pack sync refused: {e}");
            Outcome::Failed
        }
    }
}

/// The sync for one plugin run: one thread that syncs on request, and for `watch` one
/// that polls the files.
pub(crate) struct BundledIconPacks {
    requests: Sender<()>,
}

impl BundledIconPacks {
    /// Start the sync if the environment asks for it. `None` when it is off or there is
    /// no plugin directory to read.
    pub(crate) fn from_env(cx: &Context, events: Sender<RuntimeMsg>) -> Option<Arc<Self>> {
        let mode = SyncMode::parse(std::env::var(MODE_VAR).ok().as_deref());
        if mode == SyncMode::Off {
            return None;
        }
        let Some(root) = packs_root() else {
            tracing::warn!(
                "bundled icon packs not synced: no manifest.json next to the executable or up to \
                 two folders above it, and {ROOT_VAR} is not set"
            );
            return None;
        };
        let root = std::path::absolute(&root).unwrap_or(root);
        Self::start(cx.clone(), root, mode, events)
    }

    fn start(
        cx: Context,
        root: PathBuf,
        mode: SyncMode,
        events: Sender<RuntimeMsg>,
    ) -> Option<Arc<Self>> {
        // One pending request is enough: a sync reads everything afresh.
        let (tx, rx) = bounded::<()>(1);
        let spawned = {
            let root = root.clone();
            std::thread::Builder::new()
                .name("macrodeck-icon-packs".into())
                .spawn(move || run(cx, root, rx, events))
        };
        if let Err(e) = spawned {
            tracing::warn!("no thread for the bundled icon pack sync: {e}");
            return None;
        }
        let this = Arc::new(Self { requests: tx });
        if mode == SyncMode::Watch {
            let weak = Arc::downgrade(&this);
            let spawned = std::thread::Builder::new()
                .name("macrodeck-icon-packs-watch".into())
                .spawn(move || watch(root, weak));
            if let Err(e) = spawned {
                tracing::warn!("no thread to watch the bundled icon packs: {e}");
            }
        }
        Some(this)
    }

    /// Sync soon (a session opened, or a file changed). Never blocks.
    pub(crate) fn request(&self) {
        let _ = self.requests.try_send(());
    }
}

fn run(cx: Context, root: PathBuf, requests: Receiver<()>, events: Sender<RuntimeMsg>) {
    let unsupported = AtomicBool::new(false);
    while requests.recv().is_ok() {
        if !cx.md().is_connected() {
            continue;
        }
        let changed = !unsupported.load(Ordering::Relaxed) && sync(&cx, &root, &unsupported);
        // Whatever happened, lookups need not wait any longer.
        let _ = events.send(RuntimeMsg::IconPacksReady { changed });
    }
}

/// One sync; whether the host's packs changed.
fn sync(cx: &Context, root: &Path, unsupported: &AtomicBool) -> bool {
    let packs = match read_entries(root).and_then(|entries| load_packs(&entries)) {
        Ok(packs) => packs,
        Err(why) => {
            tracing::warn!("bundled icon packs not synced: {why}");
            return false;
        }
    };
    match sync_once(cx.md(), &packs) {
        Outcome::Synced { changed: true } => {
            rebuild_open_views(cx);
            true
        }
        Outcome::Unsupported => {
            unsupported.store(true, Ordering::Relaxed);
            false
        }
        Outcome::Synced { changed: false } | Outcome::Failed => false,
    }
}

/// The open views may show icons of a pack that just changed: send their trees again.
fn rebuild_open_views(cx: &Context) {
    for session in cx.md().ui_hub().all() {
        session.rebuild(cx);
    }
}

/// What the watched files look like: (path, modified, length) of the manifest and each
/// pack, `None` for one that is missing.
type Signature = Vec<(PathBuf, Option<(SystemTime, u64)>)>;

fn signature(root: &Path) -> Signature {
    let manifest = root.join("manifest.json");
    let mut files = vec![manifest];
    if let Ok(entries) = read_entries(root) {
        files.extend(entries.into_iter().map(|e| e.full_path));
    }
    files
        .into_iter()
        .map(|path| {
            let stamp = std::fs::metadata(&path)
                .ok()
                .map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
            (path, stamp)
        })
        .collect()
}

/// Poll the manifest and the packs it names; request a sync once a change has settled
/// for [`DEBOUNCE`]. Ends with the sync.
fn watch(root: PathBuf, sync: std::sync::Weak<BundledIconPacks>) {
    let mut synced = signature(&root);
    let mut seen = synced.clone();
    let mut since = Instant::now();
    loop {
        std::thread::sleep(POLL);
        let Some(sync) = sync.upgrade() else { return };
        let now = signature(&root);
        if now != seen {
            seen = now;
            since = Instant::now();
        } else if seen != synced && since.elapsed() >= DEBOUNCE {
            synced = seen.clone();
            tracing::debug!("bundled icon packs changed on disk");
            sync.request();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn reads_the_icon_id_of_a_handle() {
        let handle = |id: &str| UiResource {
            resource_id: id.into(),
            content_hash: "sha256:00".into(),
            media_type: "image/png".into(),
            byte_length: 1,
        };
        let guid = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let plain = handle(&format!("app.macro-deck.plugin-icon.{guid}"));
        assert_eq!(plain.icon_id(), Some(guid));
        let aware = handle(&format!("app.macro-deck.plugin-icon.{guid}.a"));
        assert_eq!(aware.icon_id(), Some(guid));
        for other in ["ui-resource.x", "app.macro-deck.plugin-icon.nope", ""] {
            assert_eq!(handle(other).icon_id(), None, "{other}");
        }
        assert!(
            handle_of(
                Err(ProtocolError::new(codes::ICON_NOT_FOUND, "x")),
                codes::ICON_NOT_FOUND
            )
            .unwrap()
            .is_none()
        );
        let got = handle_of(
            Ok(
                serde_json::json!({"resourceId": plain.resource_id, "contentHash": "sha256:00",
                                  "mediaType": "image/png", "byteLength": 1}),
            ),
            codes::ICON_NOT_FOUND,
        )
        .unwrap();
        assert_eq!(got, Some(plain));
    }

    #[test]
    fn mode_is_sync_or_watch_or_off() {
        assert_eq!(SyncMode::parse(Some("sync")), SyncMode::Sync);
        assert_eq!(SyncMode::parse(Some(" Watch ")), SyncMode::Watch);
        for off in [None, Some(""), Some("on"), Some("true")] {
            assert_eq!(SyncMode::parse(off), SyncMode::Off, "{off:?}");
        }
    }

    #[test]
    fn safe_paths_stay_inside_the_plugin() {
        for ok in [
            "icon-packs/sck3.macroDeckIconPack",
            "a.zip",
            "a//b.zip",
            "./a.zip",
        ] {
            assert!(is_safe_relative_path(ok), "{ok}");
        }
        for bad in [
            "",
            " ",
            "/abs.zip",
            "C:/abs.zip",
            "icon-packs\\a.zip",
            "../a.zip",
            "a/../../b.zip",
        ] {
            assert!(!is_safe_relative_path(bad), "{bad}");
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("md-packs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("icon-packs")).unwrap();
        dir
    }

    #[test]
    fn reads_the_declared_packs() {
        let dir = temp_dir("read");
        std::fs::write(dir.join("icon-packs/a.macroDeckIconPack"), b"zip a").unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"id":"x","bundledIconPacks":[{"key":"a","path":"icon-packs/a.macroDeckIconPack"}]}"#,
        )
        .unwrap();
        let entries = read_entries(&dir).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            bundled_icon_pack_path_in(&dir, "a"),
            Some(dir.join("icon-packs").join("a.macroDeckIconPack"))
        );
        assert_eq!(bundled_icon_pack_path_in(&dir, "b"), None, "not declared");
        assert_eq!(entries[0].key, "a");
        let packs = load_packs(&entries).unwrap();
        assert_eq!(packs[0].bytes, b"zip a");
        assert_eq!(packs[0].content_hash, content_hash(b"zip a"));

        // No packs declared: an empty set, which removes what an earlier run synced.
        std::fs::write(dir.join("manifest.json"), r#"{"id":"x"}"#).unwrap();
        assert!(read_entries(&dir).unwrap().is_empty());

        for bad in [
            r#"{"bundledIconPacks":[{"path":"icon-packs/a.macroDeckIconPack"}]}"#,
            r#"{"bundledIconPacks":[{"key":"a","path":"../a.macroDeckIconPack"}]}"#,
            r#"{"bundledIconPacks":[null]}"#,
        ] {
            std::fs::write(dir.join("manifest.json"), bad).unwrap();
            assert!(read_entries(&dir).is_err(), "{bad}");
        }

        // One missing file stops the whole sync.
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"bundledIconPacks":[{"key":"a","path":"icon-packs/a.macroDeckIconPack"},
                                    {"key":"b","path":"icon-packs/missing.macroDeckIconPack"}]}"#,
        )
        .unwrap();
        let entries = read_entries(&dir).unwrap();
        assert!(load_packs(&entries).unwrap_err().contains("'b'"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A host that holds uploaded archives by hash, like `IPluginIconPackUploads`.
    #[derive(Default)]
    struct FakeHost {
        held: Mutex<Vec<String>>,
        calls: Mutex<Vec<String>>,
        unsupported: bool,
        forgets: bool,
    }

    impl SyncHost for FakeHost {
        fn sync_bundled(&self, packs: &[Pack]) -> Result<SyncResult, ProtocolError> {
            self.calls.lock().unwrap().push("sync".into());
            if self.unsupported {
                return Err(ProtocolError::new(codes::CAPABILITY_UNSUPPORTED, "no"));
            }
            let held = self.held.lock().unwrap();
            let mut missing: Vec<String> = Vec::new();
            for p in packs {
                if !held.contains(&p.content_hash) && !missing.contains(&p.content_hash) {
                    missing.push(p.content_hash.clone());
                }
            }
            Ok(SyncResult {
                changed: missing.is_empty() && !packs.is_empty(),
                upload_required: missing,
            })
        }

        fn upload(&self, bytes: &[u8]) -> Result<(), ProtocolError> {
            self.calls.lock().unwrap().push("upload".into());
            if !self.forgets {
                self.held.lock().unwrap().push(content_hash(bytes));
            }
            Ok(())
        }
    }

    fn pack(key: &str, bytes: &[u8]) -> Pack {
        Pack {
            key: key.into(),
            bytes: bytes.to_vec(),
            content_hash: content_hash(bytes),
        }
    }

    #[test]
    fn uploads_what_the_host_lacks_then_syncs_again() {
        let host = FakeHost::default();
        // Two keys, one archive: uploaded once.
        let packs = [pack("a", b"same"), pack("b", b"same")];
        assert_eq!(sync_once(&host, &packs), Outcome::Synced { changed: true });
        assert_eq!(*host.calls.lock().unwrap(), ["sync", "upload", "sync"]);

        host.calls.lock().unwrap().clear();
        assert_eq!(sync_once(&host, &packs), Outcome::Synced { changed: true });
        assert_eq!(*host.calls.lock().unwrap(), ["sync"], "nothing to upload");
    }

    #[test]
    fn stops_when_the_host_keeps_asking() {
        let host = FakeHost {
            forgets: true,
            ..Default::default()
        };
        assert_eq!(sync_once(&host, &[pack("a", b"x")]), Outcome::Failed);
        assert_eq!(*host.calls.lock().unwrap(), ["sync", "upload", "sync"]);
    }

    #[test]
    fn an_unsupported_host_turns_it_off() {
        let host = FakeHost {
            unsupported: true,
            ..Default::default()
        };
        assert_eq!(sync_once(&host, &[pack("a", b"x")]), Outcome::Unsupported);
    }

    #[test]
    fn declares_the_wire_shape() {
        let p = pack("sck3", b"zip");
        let args = SyncArguments {
            packs: vec![PackDeclaration {
                key: &p.key,
                content_hash: &p.content_hash,
                byte_length: p.bytes.len(),
            }],
        };
        let v = serde_json::to_value(&args).unwrap();
        assert_eq!(v["packs"][0]["key"], "sck3");
        assert_eq!(v["packs"][0]["contentHash"], p.content_hash.as_str());
        assert_eq!(v["packs"][0]["byteLength"], 3);
        let r: SyncResult =
            serde_json::from_value(serde_json::json!({"uploadRequired":["h"]})).unwrap();
        assert_eq!(r.upload_required, ["h"]);
        assert!(!r.changed);
    }
}
