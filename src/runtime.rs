// runtime.rs
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use crate::{
    action_manager::{ActionManager, dispatch},
    adapters_manager::AdapterManager,
    bus::Emitter,
    events::{AdapterControl, AdapterTarget, RuntimeMsg},
    hooks::AppHooks,
    incoming::IncomingEvent,
    launch::LaunchArgs,
    plugin::Plugin,
    sd_protocol::{self, SdClient},
};
use crossbeam_channel::{select, unbounded};
use tracing::{debug, error, info, trace, warn};
use websocket::{ClientBuilder, OwnedMessage};

fn drain_outgoing(
    outq: &mut VecDeque<sd_protocol::outgoing::OutgoingEvent>,
    writer: &Arc<Mutex<websocket::sender::Writer<std::net::TcpStream>>>,
) {
    const DRAIN_PER_TICK: usize = 8;
    for _ in 0..DRAIN_PER_TICK {
        let Some(msg) = outq.pop_front() else {
            break;
        };
        match serde_json::to_string(&msg) {
            Ok(text) => {
                if let Ok(mut w) = writer.lock() {
                    if let Err(e) = w.send_message(&OwnedMessage::Text(text)) {
                        error!("❌ websocket send: {:?}", e);
                        outq.push_front(msg);
                        break;
                    }
                } else {
                    error!("❌ writer mutex poisoned");
                    outq.push_front(msg);
                    break;
                }
            }
            Err(e) => error!("❌ serialize outgoing: {:?}", e),
        }
    }
}

pub fn run_with_defaults(plugin: Plugin, args: LaunchArgs) -> anyhow::Result<()> {
    let url = crate::launch::ws_url(args.port);
    run_inner(plugin, args, &url)
}

/// Run the plugin runtime (non-generic;
fn run_inner(plugin: Plugin, args: LaunchArgs, url: &str) -> anyhow::Result<()> {
    // ---------- connect ----------
    info!("🔗 connecting websocket: {}", url);

    let client = ClientBuilder::new(url)?.connect_insecure()?;
    let (mut reader, writer_raw) = client.split()?;
    let writer = Arc::new(Mutex::new(writer_raw));

    // ---------- single bus for everything ----------
    let (rt_tx, rt_rx) = unbounded::<RuntimeMsg>();

    // ---------- sd client + context ----------
    // SdClient should internally do: tx.send(RuntimeMsg::Outgoing(...))
    let sd = Arc::new(SdClient::new(rt_tx.clone(), args.plugin_uuid.clone()));

    let emitter = Emitter::new(rt_tx.clone());
    let bus = Arc::new(emitter);

    // Now build the Context with enriched Extensions
    let cx = plugin.make_context(Arc::clone(&sd), args.plugin_uuid.clone(), bus);

    // ---------- register with Stream Deck ----------
    {
        let register_msg = serde_json::json!({
            "event": args.register_event,
            "uuid": args.plugin_uuid
        });
        writer
            .lock()
            .map_err(|_| anyhow::anyhow!("writer mutex poisoned"))?
            .send_message(&OwnedMessage::Text(register_msg.to_string()))?;
    }
    info!("✅ registered: {}", args.plugin_uuid);

    // ---------- fire init hooks ----------
    plugin.hooks().fire_init(&cx);

    cx.sd().get_global_settings();

    // ---------- reader thread (websocket -> RuntimeMsg::Incoming) ----------
    {
        let tx = rt_tx.clone();
        let writer_for_reader = Arc::clone(&writer);

        // Helper to avoid log spam with huge frames
        #[inline]
        fn truncate_for_log(s: &str, max: usize) -> &str {
            if s.len() <= max {
                s
            } else {
                s.get(..max).unwrap_or(s)
            }
        }

        thread::spawn(move || {
            if let Err(p) = catch_unwind(AssertUnwindSafe(|| {
                for incoming in reader.incoming_messages() {
                    match incoming {
                        Ok(OwnedMessage::Text(text)) => {
                            let parsed: Result<sd_protocol::incoming::IncomingEvent, _> =
                                serde_json::from_str(&text);

                            match parsed {
                                Ok(ev) => {
                                    trace!("📥 WebSocket incoming: {:#?}", ev);
                                    trace!("📥 WebSocket raw: {}", truncate_for_log(&text, 4096));
                                    let _ = tx.send(RuntimeMsg::Incoming(ev));
                                }
                                Err(err) => {
                                    warn!(
                                        "⚠️ unrecognized SD event: {} | raw = {}",
                                        err,
                                        truncate_for_log(&text, 4096)
                                    );
                                }
                            }
                        }
                        Ok(OwnedMessage::Close(_)) => {
                            debug!("🔌 websocket close received");
                            let _ = tx.send(RuntimeMsg::Exit);
                            break;
                        }
                        Ok(OwnedMessage::Ping(payload)) => {
                            if let Ok(mut w) = writer_for_reader.lock() {
                                let _ = w.send_message(&OwnedMessage::Pong(payload));
                            }
                            debug!("🔄 websocket ping received");
                        }
                        Ok(OwnedMessage::Pong(_)) => {
                            debug!("🔄 websocket pong received");
                        }
                        Ok(OwnedMessage::Binary(_)) => {
                            // If you want, handle Binary similarly (see commented code above)
                            warn!("⚠️ unrecognized binary message");
                        }
                        Err(e) => {
                            error!("❌ websocket read: {:?}", e);
                            break;
                        }
                    }
                }
            })) {
                error!("❌ reader thread panicked: {:?}", p);
            }
        });
    }

    // ---------- adapters ----------
    let mut adapter_mgr = AdapterManager::new(plugin.adapters(), cx.bus());

    // Start adapters with Eager policy right away
    adapter_mgr.start_by_policy(&cx, crate::adapters::StartPolicy::Eager);
    // ---------- hooks + action manager ----------
    let hooks: AppHooks = plugin.hooks().clone();
    let mut mgr: ActionManager = ActionManager::new(plugin.actions().clone());

    // ---------- tiny burst buffer for outgoing ----------
    let mut outq: VecDeque<sd_protocol::outgoing::OutgoingEvent> = VecDeque::new();

    // ---------- main loop ----------
    use RuntimeMsg::*;
    loop {
        select! {
            recv(rt_rx) -> msg => {
                match msg {
                    // ---------- incoming SD events ----------
                    Ok(Incoming(ev)) => {
                        hooks.fire_incoming(&cx, &ev);

                        // fire hooks and adapters
                        match &ev {
                            IncomingEvent::ApplicationDidLaunch { payload } => {
                                adapter_mgr.on_application_did_launch(&cx);
                                hooks.fire_application_did_launch(&cx, &payload.application);
                            }
                            IncomingEvent::ApplicationDidTerminate { payload } => {
                                adapter_mgr.on_application_did_terminate();
                                hooks.fire_application_did_terminate(&cx, &payload.application);
                            }
                            IncomingEvent::DeviceDidConnect { device, device_info } => {
                                hooks.fire_device_did_connect(&cx, device, device_info);
                            }
                            IncomingEvent::DeviceDidDisconnect { device } => {
                                hooks.fire_device_did_disconnect(&cx, &device);
                            }
                            IncomingEvent::DeviceDidChange { device, device_info } => {
                                hooks.fire_device_did_change(&cx, device, device_info);
                            }
                            IncomingEvent::DidReceiveDeepLink { payload } => {
                                hooks.fire_did_receive_deep_link(&cx, &payload.url);
                            }
                            IncomingEvent::DidReceiveGlobalSettings { payload, .. } => {
                                cx.globals().hydrate_from_sd(payload.settings.clone());
                                hooks.fire_did_receive_global_settings(&cx, &payload.settings);
                            }
                            _ => {}
                        }

                        // dispatch to actions
                        dispatch(&mut mgr, &cx, &plugin, ev);
                    }

                    // ---------- outgoing SD messages ----------
                    Ok(Outgoing(msg)) => {
                        hooks.fire_outgoing(&cx, &msg);
                        let was_empty = outq.is_empty();
                        outq.push_back(msg);
                        if was_empty {
                            // quick flush, more than 8 messages per tick is unlikely
                            drain_outgoing(&mut outq, &writer);
                        }
                    }

                    Ok(Publish(event)) => {
                        hooks.fire_action_notify(&cx, &event);
                        hooks.fire_adapter_notify(&cx, &AdapterTarget::All, event.as_ref());
                        let name = event.name();
                        mgr.notify_topic(&cx, name, Arc::clone(&event));
                        adapter_mgr.notify_topic_name(name, event);
                    }
                    // ---------- typed action notify ----------
                    Ok(ActionNotify { target, event }) => {
                        hooks.fire_action_notify(&cx, &event);
                        mgr.notify_target(&cx, target, event);
                    }

                    // ---------- typed adapter notify ----------
                    Ok(AdapterNotify { target, event }) => {
                        hooks.fire_adapter_notify(&cx, &target, event.as_ref());
                        adapter_mgr.notify_target(target, event);
                    }

                    // ---------- adapter control ----------
                    Ok(RuntimeMsg::Adapter(ctl)) => {
                        hooks.fire_adapter_control(&cx, &ctl);
                        match ctl {
                            AdapterControl::Start(target) => match target {
                                AdapterTarget::All         => adapter_mgr.start_all(&cx),
                                AdapterTarget::Policy(p)   => adapter_mgr.start_by_policy(&cx, p),
                                AdapterTarget::Name(n)     => adapter_mgr.start_by_name(&cx, n),
                                AdapterTarget::Label(l)    => adapter_mgr.start_by_label(&cx, l),
                            },
                            AdapterControl::Stop(target) => match target {
                                AdapterTarget::All         => adapter_mgr.stop_all(),
                                AdapterTarget::Policy(p)   => adapter_mgr.stop_by_policy(p),
                                AdapterTarget::Name(n)     => adapter_mgr.stop_by_name(n),
                                AdapterTarget::Label(l)    => adapter_mgr.stop_by_label(l),
                            },
                            AdapterControl::Restart(target) => match target {
                                AdapterTarget::All         => adapter_mgr.restart_all(&cx),
                                AdapterTarget::Policy(p)   => adapter_mgr.restart_by_policy(&cx, p),
                                AdapterTarget::Name(n)     => adapter_mgr.restart_by_name(&cx, n),
                                AdapterTarget::Label(l)    => adapter_mgr.restart_by_label(&cx, l),
                            },
                        }
                    }

                    // ---------- exit ----------
                    Ok(Exit) => {
                        hooks.fire_exit(&cx);
                        info!( "🔚 runtime exit requested");
                        break;
                    }

                    Err(err) => {
                        error!( "❌ runtime channel error: {:?}", err);
                        break;
                    }, // bus closed
                }
            }

            default(Duration::from_millis(100)) => {
                drain_outgoing(&mut outq, &writer);
                hooks.fire_tick(&cx);
                adapter_mgr.tick();
            }
        }
    }

    // ---------- shutdown ----------
    adapter_mgr.shutdown();

    info!("🔚 runtime shutdown complete");

    Ok(())
}
