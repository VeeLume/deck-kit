// runtime.rs — wires the plugin together and runs the runtime (dispatcher) thread.
//!
//! Threads, mirroring streamdeck-lib:
//! - **runtime thread** (std): owns hooks, the action registry's notify fan-out and the
//!   `AdapterManager`; drains the one `RuntimeMsg` channel the bus writes to.
//! - **session** (tokio): HTTP bootstrap, the WebSocket, capability dispatch; action
//!   handlers run on tokio's blocking pool so they can call the host synchronously.
//! - **adapters**: their own threads, as on Stream Deck.

use crossbeam_channel::{Receiver, unbounded};
use deck_core::{AdapterManager, AdapterTarget, Context, StartPolicy};
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use crate::action_registry::ActionRegistry;
use crate::bus::{Emitter, RuntimeMsg, SessionEvent};
use crate::context::MdPlatform;
use crate::health::{self, Info, SessionStatus};
use crate::hooks::{AppHooks, HookEvent};
use crate::host_watch;
use crate::launch::{LaunchConfig, Mode};
use crate::md_protocol::MdClient;
use crate::plugin::Plugin;
use crate::session::{self, SessionDeps};

pub(crate) async fn run(plugin: Plugin, cfg: LaunchConfig) -> anyhow::Result<()> {
    let shutdown = CancellationToken::new();
    let status = Arc::new(SessionStatus::default());
    let name = plugin.name.clone().unwrap_or_else(|| cfg.plugin_id.clone());

    if let Some(addr) = cfg.health_addr {
        let info = Arc::new(Info {
            plugin_id: cfg.plugin_id.clone(),
            name: name.clone(),
            version: plugin.version.clone(),
            mode: format!("{:?}", cfg.mode),
        });
        let s = status.clone();
        tokio::spawn(async move {
            if let Err(e) = health::serve(addr, s, info).await {
                tracing::error!("health endpoint failed: {e:#}");
            }
        });
    }
    if cfg.mode == Mode::Managed
        && let Some(pid) = cfg.host_pid
    {
        tokio::spawn(host_watch::watch(pid, shutdown.clone()));
    }

    // ---------- bus, client, context ----------
    let (rt_tx, rt_rx) = unbounded::<RuntimeMsg>();
    let client = MdClient::new();
    let platform = Arc::new(MdPlatform {
        client: client.clone(),
        data_dir: cfg.data_dir.as_ref().map(PathBuf::from),
        mode: cfg.mode,
    });
    let cx = Context::new(
        cfg.plugin_id.clone(),
        plugin.exts.clone(),
        Arc::new(Emitter::new(rt_tx.clone())),
        platform,
    );
    let registry = Arc::new(ActionRegistry::new(plugin.actions));
    status
        .declared
        .store(registry.len(), std::sync::atomic::Ordering::Relaxed);

    // ---------- runtime thread ----------
    let dispatcher = {
        let (cx, registry, hooks, adapters) =
            (cx.clone(), registry.clone(), plugin.hooks, plugin.adapters);
        std::thread::Builder::new()
            .name("macrodeck-runtime".into())
            .spawn(move || dispatch_loop(cx, registry, hooks, adapters, rt_rx))?
    };

    // ---------- session (until stop) ----------
    let result = session::run(SessionDeps {
        cfg,
        name,
        version: plugin.version,
        registry,
        cx,
        client: client.clone(),
        events: rt_tx.clone(),
        status,
        shutdown,
    })
    .await;

    client.detach();
    let _ = rt_tx.send(RuntimeMsg::Exit);
    let _ = tokio::task::spawn_blocking(move || dispatcher.join()).await;
    result
}

fn dispatch_loop(
    cx: Context,
    registry: Arc<ActionRegistry>,
    hooks: AppHooks,
    adapters: Vec<Arc<dyn deck_core::Adapter + Send + Sync>>,
    rx: Receiver<RuntimeMsg>,
) {
    hooks.fire(&cx, &HookEvent::Init);
    registry.init_all(&cx);

    let mut adapter_mgr = AdapterManager::new(&adapters, cx.bus());
    adapter_mgr.start_by_policy(&cx, StartPolicy::Eager);
    // Macro Deck has no "monitored application" signal, so OnAppLaunch adapters only start
    // through bus.adapter(AdapterControl::Start(..)).

    use RuntimeMsg::*;
    while let Ok(msg) = rx.recv() {
        match msg {
            Publish(event) => {
                hooks.fire(&cx, &HookEvent::ActionNotify(&event));
                hooks.fire(&cx, &HookEvent::AdapterNotify(&AdapterTarget::All, &event));
                registry.notify_topic(&cx, event.name(), &event);
                adapter_mgr.notify_topic_name(event.name(), event);
            }
            ActionNotify { target, event } => {
                hooks.fire(&cx, &HookEvent::ActionNotify(&event));
                registry.notify_target(&cx, target, &event);
            }
            AdapterNotify { target, event } => {
                hooks.fire(&cx, &HookEvent::AdapterNotify(&target, &event));
                adapter_mgr.notify_target(target, event);
            }
            Adapter(ctl) => {
                hooks.fire(&cx, &HookEvent::AdapterControl(&ctl));
                adapter_mgr.control(&cx, ctl);
            }
            Session(SessionEvent::Opened {
                resumed,
                negotiated_version,
            }) => {
                hooks.fire(
                    &cx,
                    &HookEvent::SessionOpened {
                        resumed,
                        negotiated_version,
                    },
                );
            }
            Session(SessionEvent::Lost) => hooks.fire(&cx, &HookEvent::SessionLost),
            HostState { api, data } => hooks.fire(
                &cx,
                &HookEvent::HostState {
                    api: &api,
                    data: &data,
                },
            ),
            Exit => break,
        }
    }

    hooks.fire(&cx, &HookEvent::Exit);
    adapter_mgr.shutdown();
    tracing::info!("runtime exit");
}
