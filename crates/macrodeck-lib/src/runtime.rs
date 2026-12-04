// runtime.rs — wires the plugin together and runs the runtime (dispatcher) thread.
//!
//! Threads, mirroring streamdeck-lib:
//! - **runtime thread** (std): drains the one `RuntimeMsg` channel. Bus traffic goes to
//!   `deck_core::CoreRuntime` (hooks, adapters, notify fan-out), shared with streamdeck-lib;
//!   session events become hook events here.
//! - **session** (the thread `run_plugin` was called on): HTTP bootstrap, then one loop that
//!   owns the WebSocket.
//! - **workers**: a pool that runs capability handlers, so they can block and call the host.
//! - **health** and **host watch**: one small thread each.
//! - **adapters**: their own threads, as on Stream Deck.

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use deck_core::{Context, CoreRuntime};
use std::path::PathBuf;
use std::sync::Arc;

use crate::bus::{Emitter, RuntimeMsg, SessionEvent};
use crate::capability::Capability;
use crate::capability::actions::CancelToken;
use crate::capability::actions::registry::ActionRegistry;
use crate::capability::devices::registry::DeviceRegistry;
use crate::capability::events::registry::EventRegistry;
use crate::capability::icon::PluginIcon;
use crate::capability::layouts::registry::LayoutRegistry;
use crate::capability::setup::registry::SetupRegistry;
use crate::capability::ui::registry::UiRegistry;
use crate::capability::variables::registry::VariableRegistry;
use crate::capability::widget_types::registry::WidgetTypeRegistry;
use crate::context::{MdContextExt, MdPlatform};
use crate::health::{self, Info, SessionStatus};
use crate::hooks::{AppHooks, HookEvent};
use crate::host_log;
use crate::host_watch;
use crate::icon_packs::BundledIconPacks;
use crate::launch::{LaunchConfig, Mode};
use crate::md_protocol::{MdClient, host_apis};
use crate::plugin::Plugin;
use crate::session::{self, Invocations, SessionDeps};

pub(crate) fn run(plugin: Plugin, cfg: LaunchConfig) -> anyhow::Result<()> {
    let shutdown = CancelToken::default();
    let status = Arc::new(SessionStatus::default());
    let name = plugin.name.clone().unwrap_or_else(|| cfg.plugin_id.clone());

    if let Some(addr) = &cfg.health_addr {
        let info = Info {
            plugin_id: cfg.plugin_id.clone(),
            name: name.clone(),
            version: plugin.version.clone(),
            mode: format!("{:?}", cfg.mode),
        };
        health::spawn(addr, status.clone(), info)?;
    }
    if cfg.mode == Mode::Managed
        && let Some(pid) = cfg.host_pid
    {
        host_watch::spawn(pid, shutdown.clone())?;
    }

    // ---------- bus, client, context ----------
    let (rt_tx, rt_rx) = unbounded::<RuntimeMsg>();
    let client = MdClient::new();
    client.layout_catalog().bind(&cfg.plugin_id);
    let offers_layouts = !plugin.layouts.is_empty() || plugin.devices.is_some();
    for layout in plugin.layouts {
        client.layout_catalog().put(layout);
    }
    client.widget_type_catalog().bind(&cfg.plugin_id);
    let offers_widget_types = !plugin.widget_types.is_empty();
    for widget_type in plugin.widget_types {
        client.widget_type_catalog().put(widget_type);
    }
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
    host_log::spawn_shipper(client.clone(), shutdown.clone());
    let icon = crate::launch::plugin_dir()
        .and_then(|dir| PluginIcon::from_manifest(&dir))
        .map(Arc::new);
    let icon_packs = BundledIconPacks::from_env(&cx, rt_tx.clone());

    // ---------- runtime thread ----------
    // The session starts only once hooks and actions are initialised, so the host can
    // never invoke an action before its `init`.
    let (ready_tx, ready_rx) = bounded::<()>(1);
    let dispatcher = {
        let (cx, registry, hooks, adapters) =
            (cx.clone(), registry.clone(), plugin.hooks, plugin.adapters);
        let uploads = OnConnect {
            icon: icon.clone(),
            icon_packs,
        };
        std::thread::Builder::new()
            .name("macrodeck-runtime".into())
            .spawn(move || dispatch_loop(cx, registry, hooks, adapters, uploads, rt_rx, ready_tx))?
    };
    let _ = ready_rx.recv();

    // ---------- session (until stop), on this thread ----------
    let mut capabilities: Vec<Arc<dyn Capability>> = vec![registry];
    // Without a provider the plugin has no `variables` kind, so the host's undeclared
    // `variables/describe` at registration is answered CAPABILITY_UNSUPPORTED.
    if !plugin.variables.is_empty() {
        capabilities.push(Arc::new(VariableRegistry::new(plugin.variables)));
    }
    if !plugin.events.is_empty() {
        capabilities.push(Arc::new(EventRegistry::new(plugin.events, name.clone())));
    }
    if let Some(icon) = &icon {
        capabilities.push(icon.clone());
    }
    if let Some(setup) = plugin.setup {
        capabilities.push(Arc::new(SetupRegistry::new(setup)));
    }
    // The device kind is bound before the layout kind's `session_opened` asks for it:
    // with a device provider, layouts and devices are registered by one thread, in order.
    if let Some(provider) = plugin.devices {
        let devices = DeviceRegistry::new(client.clone(), provider, name.clone());
        capabilities.push(Arc::new(devices));
    }
    if let Some(provider) = plugin.ui {
        capabilities.push(Arc::new(UiRegistry::new(client.clone(), provider)));
    }
    if offers_widget_types {
        let widget_types = WidgetTypeRegistry::new(client.clone(), name.clone());
        capabilities.push(Arc::new(widget_types));
    }
    if offers_layouts {
        capabilities.push(Arc::new(LayoutRegistry::new(client.clone(), name.clone())));
    }
    session::run(&SessionDeps {
        cfg,
        name,
        version: plugin.version,
        capabilities,
        cx,
        client: client.clone(),
        events: rt_tx.clone(),
        invocations: Invocations::new(status.clone()),
        status,
        shutdown,
    });

    client.detach();
    let _ = rt_tx.send(RuntimeMsg::Exit);
    let _ = dispatcher.join();
    Ok(())
}

/// What goes to the host again with every connection, off the session thread.
struct OnConnect {
    icon: Option<Arc<PluginIcon>>,
    /// The development sync of bundled icon packs, when the environment asks for it.
    icon_packs: Option<Arc<BundledIconPacks>>,
}

fn dispatch_loop(
    cx: Context,
    registry: Arc<ActionRegistry>,
    hooks: AppHooks,
    adapters: Vec<Arc<dyn deck_core::Adapter + Send + Sync>>,
    on_connect: OnConnect,
    rx: Receiver<RuntimeMsg>,
    ready: Sender<()>,
) {
    let mut core = CoreRuntime::new(cx.clone(), hooks, &adapters);
    core.init();
    registry.init_all(&cx);
    // Macro Deck has no "monitored application" signal, so OnAppLaunch adapters only start
    // through bus.adapter(AdapterControl::Start(..)).
    core.start_eager_adapters();
    let _ = ready.send(());

    let mut actions: &ActionRegistry = &registry;
    while let Ok(msg) = rx.recv() {
        match msg {
            RuntimeMsg::Core(msg) => core.handle(msg, &mut actions),
            RuntimeMsg::Session(SessionEvent::Opened {
                resumed,
                negotiated_version,
            }) => {
                // The host takes the icon with each connection; the upload waits for its
                // acknowledgements, so it gets a thread of its own.
                // With a development sync, its thread says when the packs are ready.
                let packs_ready_now = match &on_connect.icon_packs {
                    Some(icon_packs) => {
                        icon_packs.request();
                        false
                    }
                    None => true,
                };
                if let Some(icon) = &on_connect.icon {
                    let (icon, client) = (icon.clone(), cx.md().clone());
                    let spawned = std::thread::Builder::new()
                        .name("macrodeck-icon".into())
                        .spawn(move || icon.upload(&client));
                    if let Err(e) = spawned {
                        tracing::warn!("no thread for the plugin icon upload: {e}");
                    }
                }
                core.fire(&HookEvent::SessionOpened {
                    resumed,
                    negotiated_version,
                });
                if packs_ready_now {
                    core.fire(&HookEvent::IconPacksReady { changed: false });
                }
            }
            RuntimeMsg::IconPacksReady { changed } => {
                core.fire(&HookEvent::IconPacksReady { changed })
            }
            RuntimeMsg::Session(SessionEvent::Lost) => core.fire(&HookEvent::SessionLost),
            RuntimeMsg::HostState { api, data } => {
                if api == host_apis::CONFIG {
                    core.fire(&HookEvent::ConfigChanged);
                }
                core.fire(&HookEvent::HostState {
                    api: &api,
                    data: &data,
                })
            }
            RuntimeMsg::Exit => break,
        }
    }

    core.shutdown();
    tracing::info!("runtime exit");
}
