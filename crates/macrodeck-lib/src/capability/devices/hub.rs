// capability/devices/hub.rs — what the runtime holds for the `device-provider` kind: the
// provider, the devices the plugin offers and the open sessions.
//!
//! Devices are kept here rather than by the plugin because the host reads the catalogue
//! back when the plugin connects (`device-provider`/`devices`) and every new session
//! registers it again: a device is registered once and survives reconnects.
//!
//! A session delivers to the provider under its own lock, with the revision checks inside
//! it. Worker threads serve the host's pushes in parallel, so without the lock an older
//! picture could reach the hardware after a newer one.

use deck_core::Context;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use super::{Device, DevicePresence, DeviceProvider, DeviceSession, DeviceSurface, KeyImage};

#[derive(Default)]
pub(crate) struct DeviceHub {
    provider: OnceLock<Arc<dyn DeviceProvider>>,
    devices: Mutex<Vec<Device>>,
    /// By session id.
    sessions: Mutex<HashMap<String, Arc<OpenSession>>>,
    /// Devices whose session was reopened to get key images, in this connection.
    reopened: Mutex<HashSet<String>>,
}

impl DeviceHub {
    pub(crate) fn bind(&self, provider: Arc<dyn DeviceProvider>) {
        let _ = self.provider.set(provider);
    }

    pub(crate) fn has_provider(&self) -> bool {
        self.provider.get().is_some()
    }

    pub(crate) fn provider(&self) -> Option<Arc<dyn DeviceProvider>> {
        self.provider.get().cloned()
    }

    // ---- the catalogue ------------------------------------------------------

    /// Add a device, or replace the one under the same id.
    pub(crate) fn put(&self, device: Device) {
        let mut devices = self.devices.lock().unwrap();
        match devices.iter_mut().find(|d| d.id == device.id) {
            Some(known) => *known = device,
            None => devices.push(device),
        }
    }

    pub(crate) fn remove(&self, device_id: &str) {
        self.devices.lock().unwrap().retain(|d| d.id != device_id);
    }

    /// False when the plugin offers no such device.
    pub(crate) fn set_presence(&self, device_id: &str, presence: DevicePresence) -> bool {
        let mut devices = self.devices.lock().unwrap();
        match devices.iter_mut().find(|d| d.id == device_id) {
            Some(device) => {
                device.presence = presence;
                true
            }
            None => false,
        }
    }

    pub(crate) fn devices(&self) -> Vec<Device> {
        self.devices.lock().unwrap().clone()
    }

    pub(crate) fn device(&self, device_id: &str) -> Option<Device> {
        let devices = self.devices.lock().unwrap();
        devices.iter().find(|d| d.id == device_id).cloned()
    }

    // ---- sessions -----------------------------------------------------------

    /// Start a session. Returns it and the sessions of the same device it replaces (the
    /// host opens a new one after a reconnect without closing the old).
    pub(crate) fn open(&self, info: DeviceSession) -> (Arc<OpenSession>, Vec<Arc<OpenSession>>) {
        let mut sessions = self.sessions.lock().unwrap();
        let stale: Vec<String> = sessions
            .values()
            .filter(|s| s.info.provider_device_id == info.provider_device_id)
            .map(|s| s.info.id.clone())
            .collect();
        let replaced = stale.iter().filter_map(|id| sessions.remove(id)).collect();
        let session = Arc::new(OpenSession::new(info));
        sessions.insert(session.info.id.clone(), session.clone());
        (session, replaced)
    }

    pub(crate) fn session(&self, session_id: &str) -> Option<Arc<OpenSession>> {
        self.sessions.lock().unwrap().get(session_id).cloned()
    }

    /// The open session of a device, by the id the plugin registered it under.
    pub(crate) fn session_of(&self, provider_device_id: &str) -> Option<Arc<OpenSession>> {
        let sessions = self.sessions.lock().unwrap();
        sessions
            .values()
            .find(|s| s.info.provider_device_id == provider_device_id)
            .cloned()
    }

    /// Forget a session; the caller closes it.
    pub(crate) fn take(&self, session_id: &str) -> Option<Arc<OpenSession>> {
        self.sessions.lock().unwrap().remove(session_id)
    }

    /// Whether this is the first time in this connection that the device's session is
    /// reopened for key images. Once only: a host that answers the same way again is not
    /// asked in a loop.
    pub(crate) fn first_reopen(&self, provider_device_id: &str) -> bool {
        let mut reopened = self.reopened.lock().unwrap();
        reopened.insert(provider_device_id.to_string())
    }

    pub(crate) fn take_all(&self) -> Vec<Arc<OpenSession>> {
        self.reopened.lock().unwrap().clear();
        let mut sessions = self.sessions.lock().unwrap();
        sessions.drain().map(|(_, s)| s).collect()
    }
}

/// One open device session and what it last showed.
pub(crate) struct OpenSession {
    pub(crate) info: DeviceSession,
    /// The newest surface; the empty one until the host sent the first.
    surface: RwLock<Arc<DeviceSurface>>,
    /// Held while the provider is told something.
    delivery: Mutex<Delivery>,
    /// The widget a held key went down on, by `(row, column)`: its release names the same
    /// widget even when the surface changed under the finger.
    held: Mutex<HashMap<(u32, u32), String>>,
}

#[derive(Default)]
struct Delivery {
    closed: bool,
    /// The last picture applied per cell.
    key_revisions: HashMap<(u32, u32), i64>,
}

impl OpenSession {
    fn new(info: DeviceSession) -> Self {
        Self {
            info,
            surface: RwLock::new(Arc::new(DeviceSurface::default())),
            delivery: Mutex::new(Delivery::default()),
            held: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn surface(&self) -> Arc<DeviceSurface> {
        self.surface.read().unwrap().clone()
    }

    /// Take a pushed surface and tell the provider, unless the session ended or a newer
    /// one was already applied.
    pub(crate) fn apply_surface(
        &self,
        cx: &Context,
        provider: &dyn DeviceProvider,
        surface: DeviceSurface,
    ) -> bool {
        let delivery = self.delivery.lock().unwrap();
        if delivery.closed || surface.revision <= self.surface().revision {
            return false;
        }
        let surface = Arc::new(surface);
        *self.surface.write().unwrap() = surface.clone();
        provider.surface_changed(cx, &self.info, &surface);
        true
    }

    /// Hand a key picture to the provider, unless the session ended or the cell already
    /// shows that revision or a newer one.
    pub(crate) fn apply_key_image(
        &self,
        cx: &Context,
        provider: &dyn DeviceProvider,
        image: &KeyImage,
    ) -> bool {
        let mut delivery = self.delivery.lock().unwrap();
        let cell = (image.row, image.column);
        let last = delivery.key_revisions.get(&cell).copied().unwrap_or(0);
        if delivery.closed || image.revision <= last {
            return false;
        }
        delivery.key_revisions.insert(cell, image.revision);
        provider.key_image_changed(cx, &self.info, image);
        true
    }

    /// End the session and tell the provider, once.
    pub(crate) fn close(&self, cx: &Context, provider: &dyn DeviceProvider, reason: Option<&str>) {
        let mut delivery = self.delivery.lock().unwrap();
        if std::mem::replace(&mut delivery.closed, true) {
            return;
        }
        self.held.lock().unwrap().clear();
        provider.session_closed(cx, &self.info, reason);
    }

    /// End the session without telling the provider (it asked for the close itself).
    pub(crate) fn close_quietly(&self) {
        self.delivery.lock().unwrap().closed = true;
        self.held.lock().unwrap().clear();
    }

    pub(crate) fn hold(&self, row: u32, column: u32, widget_id: &str) {
        let mut held = self.held.lock().unwrap();
        held.insert((row, column), widget_id.to_string());
    }

    pub(crate) fn let_go(&self, row: u32, column: u32) -> Option<String> {
        self.held.lock().unwrap().remove(&(row, column))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::capability::test_cx;

    /// Records what a provider was told, in order.
    #[derive(Default)]
    pub(crate) struct Recorder {
        pub(crate) seen: Mutex<Vec<String>>,
        pub(crate) refuse: bool,
    }

    impl Recorder {
        pub(crate) fn seen(&self) -> Vec<String> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl DeviceProvider for Recorder {
        fn session_opened(&self, _cx: &Context, session: &DeviceSession) -> Result<(), String> {
            self.seen
                .lock()
                .unwrap()
                .push(format!("open {}", session.id));
            if self.refuse {
                return Err("no such pad".into());
            }
            Ok(())
        }
        fn surface_changed(&self, _cx: &Context, _s: &DeviceSession, surface: &DeviceSurface) {
            let mut seen = self.seen.lock().unwrap();
            seen.push(format!("surface {}", surface.revision));
        }
        fn key_image_changed(&self, _cx: &Context, _s: &DeviceSession, image: &KeyImage) {
            let mut seen = self.seen.lock().unwrap();
            seen.push(format!(
                "key {},{} r{} {}b",
                image.row,
                image.column,
                image.revision,
                image.bytes.len()
            ));
        }
        fn session_closed(&self, _cx: &Context, session: &DeviceSession, reason: Option<&str>) {
            let mut seen = self.seen.lock().unwrap();
            seen.push(format!("close {} {}", session.id, reason.unwrap_or("-")));
        }
    }

    pub(crate) fn session(id: &str, device: &str) -> DeviceSession {
        DeviceSession {
            id: id.into(),
            device_id: format!("global-{device}"),
            provider_device_id: device.into(),
            key_images: None,
        }
    }

    fn image(revision: i64) -> KeyImage {
        KeyImage {
            row: 0,
            column: 1,
            revision,
            content_type: "image/jpeg".into(),
            bytes: vec![0; 3],
        }
    }

    #[test]
    fn stale_surfaces_and_pictures_are_dropped() {
        let (cx, rec) = (test_cx(), Recorder::default());
        let hub = DeviceHub::default();
        let (s, replaced) = hub.open(session("s1", "pad"));
        assert!(replaced.is_empty());

        let surface = |revision| DeviceSurface {
            revision,
            ..Default::default()
        };
        assert!(s.apply_surface(&cx, &rec, surface(2)));
        assert!(
            !s.apply_surface(&cx, &rec, surface(1)),
            "older than applied"
        );
        assert!(!s.apply_surface(&cx, &rec, surface(2)));
        assert_eq!(s.surface().revision, 2);

        assert!(s.apply_key_image(&cx, &rec, &image(2)));
        assert!(!s.apply_key_image(&cx, &rec, &image(2)));
        assert!(!s.apply_key_image(&cx, &rec, &image(1)));
        assert!(s.apply_key_image(&cx, &rec, &image(3)));

        s.close(&cx, &rec, Some("gone"));
        s.close(&cx, &rec, None);
        assert!(!s.apply_surface(&cx, &rec, surface(9)), "closed");
        assert!(!s.apply_key_image(&cx, &rec, &image(9)));
        assert_eq!(
            rec.seen(),
            [
                "surface 2",
                "key 0,1 r2 3b",
                "key 0,1 r3 3b",
                "close s1 gone"
            ]
        );
    }

    #[test]
    fn a_new_session_replaces_the_devices_old_one() {
        let hub = DeviceHub::default();
        hub.open(session("s1", "pad"));
        hub.open(session("s2", "other"));
        let (_, replaced) = hub.open(session("s3", "pad"));
        assert_eq!(replaced.len(), 1);
        assert_eq!(replaced[0].info.id, "s1");
        assert!(hub.session("s1").is_none());
        assert_eq!(hub.session_of("pad").unwrap().info.id, "s3");
        assert!(hub.take("s2").is_some());
        assert_eq!(hub.take_all().len(), 1);
    }

    #[test]
    fn the_catalogue_keeps_presence() {
        let hub = DeviceHub::default();
        hub.put(Device::new("a", "Pad"));
        hub.put(Device::new("a", "Pad again"));
        assert_eq!(hub.devices().len(), 1);
        assert!(hub.set_presence("a", DevicePresence::Offline));
        assert!(!hub.set_presence("b", DevicePresence::Offline));
        assert_eq!(hub.device("a").unwrap().presence, DevicePresence::Offline);
        hub.remove("a");
        assert!(hub.devices().is_empty());
    }
}
