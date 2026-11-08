//! Shell threads shared by both shells.
//!
//! U2 slice: the poll thread moves here verbatim from the egui binary's
//! `fn main`, so the shipped shell and the GPUI shell (`proto/gpui-shell`)
//! call one spawn function instead of keeping two copies. It is toolkit-free
//! — channels of [`Fix`] — which is the property that lets it live in the
//! lib at all.
//!
//! The map thread stays in the egui binary for now, deliberately. `MapResp`
//! carries `egui::ColorImage` (`main.rs`), and moving the spawn would drag
//! egui into the lib through the channel type. U6 replaces the handoff with
//! a raw frame type plus per-shell conversion, and the spawn follows then.
//!
//! Behaviour is unchanged: boot wire from `TFG_BACKEND_URL` / `TFG_SCENARIO`
//! env, runtime swaps over `wire_ctl`, 20x100ms sleep with shutdown check
//! and the live-wire fast lane, `UI gone` exits on dropped receivers.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::assets::scenario_json;
use crate::backend::{
    BackendError, FileReplay, LiveCmd, LiveEvent, LiveWire, MinosRest, MockPoll, PollSource,
};
use crate::geo::track::Fix;
use crate::log::Journal;
use crate::sim::{MergeSource, SimCommand, SimEvent, SimSource};

/// Runtime wire backends for the poll thread (task #39). Replay stays
/// boot-only (env).
pub enum WireKind {
    /// Explicit mock source (M10): examples/mock_backend.rs over
    /// TFG_BACKEND_URL. Never a Minos route — Minos is Live below.
    Mock(String),
    /// A built-in scenario embedded in the executable. The value is the
    /// scenario stem accepted by [`scenario_json`].
    EmbeddedReplay(String),
    Live {
        ws_url: String,
        rest_base: String,
        token: String,
        cmd_tx: Sender<LiveCmd>,
        cmd_rx: Receiver<LiveCmd>,
        event_tx: Sender<LiveEvent>,
        wake_tx: Sender<()>,
    },
    Empty,
}

/// Wire source that yields nothing: a disconnected presentation, or a
/// simulation running on sim data alone.
struct EmptyWire;

impl PollSource for EmptyWire {
    fn poll(&mut self) -> Result<Vec<Fix>, BackendError> {
        Ok(Vec::new())
    }
}

/// Build a wire source plus its status description. Live failures fall
/// back to an empty wire with the reason (feed-down reads as stale).
fn build_wire(kind: WireKind) -> Result<(Box<dyn PollSource>, String), String> {
    match kind {
        WireKind::Mock(url) => MockPoll::new(&url)
            .map(|h| (Box::new(h) as Box<dyn PollSource>, format!("mock {url}")))
            .map_err(|e| e),
        WireKind::EmbeddedReplay(name) => {
            let json = scenario_json(&name)
                .ok_or_else(|| format!("unknown built-in scenario {name}"))?;
            FileReplay::from_json(json)
                .map(|r| (Box::new(r) as Box<dyn PollSource>, format!("replay {name} (embedded)")))
                .map_err(|e| format!("embedded scenario {name}: {e}"))
        }
        WireKind::Live { ws_url, rest_base, token, cmd_tx, cmd_rx, event_tx, wake_tx } => {
            let rest = MinosRest::new(&rest_base).map_err(|e| e)?;
            match LiveWire::connect(&ws_url, &rest, &token, cmd_tx, cmd_rx, event_tx, wake_tx) {
                Ok(w) => Ok((Box::new(w) as Box<dyn PollSource>, format!("live {ws_url}"))),
                Err(e) => Ok((
                    Box::new(EmptyWire) as Box<dyn PollSource>,
                    format!("live failed ({e}); empty"),
                )),
            }
        }
        WireKind::Empty => Ok((Box::new(EmptyWire) as Box<dyn PollSource>, "empty".to_string())),
    }
}

/// Everything the poll thread takes ownership of. Plain channels and flags;
/// the caller keeps the UI-side ends it needs (`poll_rx`, `sim_cmd_tx`,
/// `sim_evt_rx`, the `wire_ctl`/`wake` senders, `shutdown`, `armed`).
pub struct PollThreadConfig {
    pub wire_ctl_rx: Receiver<WireKind>,
    pub wire_wake_rx: Receiver<()>,
    pub sim_cmd_rx: Receiver<SimCommand>,
    pub sim_evt_tx: Sender<SimEvent>,
    pub poll_tx: Sender<Vec<Fix>>,
    pub shutdown: Arc<AtomicBool>,
    pub armed: Arc<AtomicBool>,
    pub initial_log: PathBuf,
}

/// Spawn the backend poll loop. The UI owns the registry; this thread owns
/// the source and feeds mock fixes at the v0 cadence, with the sim joining
/// every round via `MergeSource` (disarmed = wire only).
pub fn spawn_poll_thread(cfg: PollThreadConfig) -> JoinHandle<()> {
    std::thread::spawn(move || {
        // Boot wire (task #39, M10): TFG_BACKEND_URL points at the
        // explicit mock (examples/mock_backend.rs) — never at Minos,
        // which is the Live wire below. Replay data is embedded; an
        // unknown scenario fails rather than reading a local file.
        let boot_kind = match std::env::var("TFG_BACKEND_URL") {
            Ok(url) => WireKind::Mock(url),
            Err(_) => match std::env::var("TFG_SCENARIO") {
                Ok(name) => WireKind::EmbeddedReplay(name),
                Err(_) => WireKind::EmbeddedReplay("empty".to_string()),
            },
        };
        let (wire, desc) = match build_wire(boot_kind) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("backend failed to start: {e}");
                return;
            }
        };
        eprintln!("backend: {desc}");
        let mut source = MergeSource::new(
            wire,
            SimSource::new_with_journal(
                cfg.sim_cmd_rx,
                cfg.sim_evt_tx,
                Journal::open(cfg.initial_log).unwrap_or_else(|e| {
                    eprintln!("session log disabled: {e}");
                    Journal::disabled()
                }),
            ),
        );
        source.set_armed_flag(cfg.armed);
        loop {
            // Runtime wire swaps from the Connection island (task #39).
            while let Ok(kind) = cfg.wire_ctl_rx.try_recv() {
                match build_wire(kind) {
                    Ok((w, desc)) => {
                        eprintln!("backend: {desc}");
                        source.set_wire(w);
                    }
                    Err(e) => eprintln!("wire swap failed: {e}"),
                }
            }
            match source.poll() {
                Ok(fixes) => {
                    if cfg.poll_tx.send(fixes).is_err() {
                        return; // UI gone
                    }
                }
                Err(e) => eprintln!("poll failed (ships keep misses): {e}"),
            }
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(100));
                if cfg.shutdown.load(Ordering::SeqCst) {
                    return;
                }
                // Live-wire fast lane: a queued socket publication cuts the
                // 2 s sleep short, so the marker moves in ~100 ms. The sim
                // cadence is untouched — this only skips idle sleeping.
                if cfg.wire_wake_rx.try_iter().count() > 0 {
                    break;
                }
            }
        }
    })
}

/// A request for one map frame: sequence, centre, zoom, pixel size, and how
/// many MapLibre pumps to spend on it.
pub type MapReq = (u64, (f64, f64), f64, (u32, u32), u32);

/// One finished map frame: the request's identity, plus RAW RGBA bytes,
/// row-major, `w` x `h`, premultiplied exactly as MapLibre produced them
/// (see [`crate::map_render::LiveMap::is_premultiplied`]).
///
/// TOOLKIT-FREE BY DESIGN, and this is the U6 handoff. It used to carry an
/// `egui::ColorImage`, which is a toolkit type in the middle of the map
/// thread's message and the reason the spawn could not leave the egui binary.
/// Each shell now converts at its own boundary: the egui console wraps these
/// bytes in a `ColorImage` where it consumes them, and the GPUI shell
/// swizzles them to BGRA for its atlas. Neither toolkit's type appears here,
/// which is what lets ONE spawn serve both binaries.
pub type MapResp = (u64, (f64, f64), f64, (u32, u32), Vec<u8>);

/// Everything the map thread needs that is not a request.
pub struct MapConfig {
    /// First centre and zoom, used for the initial frame.
    pub center: (f64, f64),
    pub zoom: f64,
    /// Initial pixel size; a request at a different size rebuilds the scene.
    pub width: u32,
    pub height: u32,
    /// MapLibre style URL — the STANDARD chart, kept so a custom ground can
    /// be given back.
    pub style: String,
    /// Prepared runtime cache (see `map_render::prepare_runtime_cache`).
    pub cache: std::path::PathBuf,
    /// Pumps for a jump (a recentre); the ordinary gesture spends fewer.
    pub jump_pump: u32,
    /// What the first frame draws under the fixes.
    pub ground: crate::ground::GroundStyle,
    /// A different ground, at any time. Newest wins, like the frames: a burst
    /// of picks is one swap, and the one that lands is the one the operator
    /// stopped on.
    pub ground_rx: std::sync::mpsc::Receiver<crate::ground::GroundStyle>,
    /// A sentence for the shell when a ground could not be drawn. The scene
    /// KEEPS the previous style: a swap the operator asked for must not leave
    /// a blank map.
    pub notice_tx: std::sync::mpsc::Sender<String>,
}

/// Spawn the map thread: it owns the persistent MapLibre scene and answers
/// requests with finished frames, newest-wins.
///
/// Moved here from the egui binary's `fn main` for U6, which is what the
/// module doc above predicted ("the spawn follows then"). The behaviour is
/// unchanged — same newest-wins drain, same resize rebuild, same off-thread
/// pixel readback — and the egui console's frames are byte-identical: it
/// converts the same RGBA it always did, one call site later.
///
/// It exits when the UI drops the request sender, dropping the scene on this
/// thread instead of racing process teardown.
pub fn spawn_map_thread(config: MapConfig) -> (Sender<MapReq>, Receiver<MapResp>, JoinHandle<()>) {
    let (req_tx, req_rx) = mpsc::channel::<MapReq>();
    let (resp_tx, resp_rx) = mpsc::channel::<MapResp>();
    let handle = std::thread::spawn(move || {
        use crate::map_render::{ground_assets, LiveMap};
        // THE GROUND'S ASSET SOURCE IS REGISTERED FIRST, before any renderer
        // exists: MapLibre caches its file sources at construction, so a
        // registration after the first scene would serve nothing at all.
        let _assets = ground_assets();
        // The scene is built LAZILY, at the size the first request asks for.
        // The map thread's own default (800x600) is not the console's: the
        // console asks for the window's own device pixels, so a map drawn
        // at the default and then stretched over the window is a soft map.
        // And a scene is EXPENSIVE to build — the style loads and the tile
        // pipeline warms — so building one at the default and then another
        // at the size that was wanted is a minute of startup nobody asked
        // for.
        let mut size = (0u32, 0u32);
        let mut scene: Option<LiveMap> = None;
        // The ground in force. Newest-wins like the frames; a scene built
        // later starts on whatever this says at that moment.
        let mut ground = config.ground.clone();
        while let Ok(first) = req_rx.recv() {
            // Newest-wins: a burst of scroll-zoom requests renders once, so
            // the texture never lags seconds behind.
            let mut latest = first;
            for newer in req_rx.try_iter() {
                latest = newer;
            }
            // A GROUND CHANGE IS A STYLE, NOT A REBUILD. The scene, the
            // camera and the size are kept; only what it draws under the
            // fixes changes.
            let mut ground_changed = false;
            for newer in config.ground_rx.try_iter() {
                ground = newer;
                ground_changed = true;
            }
            let (seq, at, zoom, px, pump) = latest;
            if scene.is_none() || px != size {
                // Window resize: rebuild the scene once at the new size.
                let built = LiveMap::new(
                    at,
                    zoom,
                    px.0.max(1),
                    px.1.max(1),
                    &config.style,
                    config.cache.clone(),
                    &ground,
                );
                scene = Some(built);
                size = px;
                // The new scene already draws `ground`.
                ground_changed = false;
            }
            let scene = scene.as_mut().expect("built just above");
            if ground_changed {
                if let Err(why) = scene.set_ground(&ground) {
                    let _ = config
                        .notice_tx
                        .send(format!("the chart could not be drawn: {why}"));
                }
            }
            scene.set_center(at, zoom);
            // Smoothness measurement: round-trip cost per frame, split so
            // tile lag can be told apart from pump sleeps and readback.
            let t0 = Instant::now();
            scene.pump(pump);
            let pump_ms = t0.elapsed().as_millis();
            let rgba = scene.frame_rgba();
            let render_ms = t0.elapsed().as_millis().saturating_sub(pump_ms);
            eprintln!(
                "map frame {seq}: {}ms (pump {pump}: {pump_ms} + {render_ms} render) at {:.4},{:.4} z{zoom:.3} {}x{}",
                pump_ms + render_ms, at.0, at.1, size.0, size.1
            );
            if resp_tx.send((seq, at, zoom, size, rgba)).is_err() {
                break; // UI gone
            }
        }
    });
    (req_tx, resp_rx, handle)
}
