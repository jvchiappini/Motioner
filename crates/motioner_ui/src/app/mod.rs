//! The editor window: input, the per-frame draw order and the live control
//! endpoint, on top of the window-free [`Editor`].
//!
//! Every gesture, shortcut and field edit becomes a [`Command`] that
//! [`Editor::execute`] runs, the same path `motioner edit` and `motioner
//! ctl` use (D-0024). `run_update` reads input against the pure layouts and
//! polls the control endpoint; `run_draw_ui` paints the composition through
//! [`LivePainter`] and the chrome on top. The wall clock only drives the
//! transport, the chrome animation and the debounced overrides write; the
//! composition pixels depend only on the document and the integer frame.

mod blur;
mod canvas;
mod drag;
mod drop;
mod pointer;
mod press;
mod project;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ferrous_engine::{
    AppContext, Color as EngineColor, DrawContext, FerrousApp, FileDropEvent, FileDropKind,
    KeyCode, Screenshot,
};
use motioner_core::{Frame, FrameRate, NodeId};
use motioner_render::LivePainter;

use crate::capture::Capture;
use crate::command::{Command, Panel as PanelId};
use crate::control::{ControlServer, Pending, Request};
use crate::editor::{Editor, Effect};
use crate::gizmo::Guide;
use crate::input::{command_for, Modifiers, Toggles};
use crate::inspect::{Editing, FieldTarget};
use crate::layout::{Hit, Layout, Rect, TransportButton};
use crate::paint::Painter;
use crate::panels::{self, OrphanRow, Stats, TooltipRequest, View};
use crate::text_field::{EditKey, TextEdit};
use crate::theme::Theme;
use crate::timeline_model;
use crate::watch_worker::WatchWorker;
use crate::{skipped_frames, InspectLayout, PreviewOptions, UiError};

use self::pointer::Pointer;

/// Keys polled every frame for shortcuts while no field is being edited.
/// Space is handled separately so a Space+drag can pan the canvas.
const SHORTCUT_KEYS: [KeyCode; 17] = [
    KeyCode::ArrowLeft,
    KeyCode::ArrowRight,
    KeyCode::ArrowUp,
    KeyCode::ArrowDown,
    KeyCode::Home,
    KeyCode::End,
    KeyCode::KeyL,
    KeyCode::KeyR,
    KeyCode::KeyG,
    KeyCode::KeyK,
    KeyCode::KeyU,
    KeyCode::KeyF,
    KeyCode::Digit1,
    KeyCode::Delete,
    KeyCode::KeyZ,
    KeyCode::KeyY,
    KeyCode::Escape,
];

/// The frame budget of an animation when vsync does not pace it (60 fps).
const FRAME_BUDGET: Duration = Duration::from_millis(16);
/// Hover time before a tooltip appears.
const TOOLTIP_DELAY: Duration = Duration::from_millis(450);
/// How long the reload pulse in the top bar lasts.
const RELOAD_PULSE: Duration = Duration::from_millis(1200);
/// How long a toast stays.
const TOAST_TIME: Duration = Duration::from_secs(5);
/// How long the "Copied" confirmation stays.
const COPIED_PULSE: Duration = Duration::from_millis(1200);

/// The preview window's state.
#[allow(clippy::struct_excessive_bools)] // independent UI flags, not a state machine
pub(crate) struct PreviewApp {
    editor: Editor,
    /// Wakes this window from background work (set in `setup`).
    waker: Option<ferrous_engine::Waker>,
    /// Background notifier for external edits while the window is idle.
    watch_worker: Option<WatchWorker>,
    /// Wall-clock deadline from `--exit-after-seconds`.
    exit_deadline: Option<Instant>,
    options: PreviewOptions,
    /// Project faces for the live painter, when the app supplied them.
    fonts: Option<motioner_render::FontSet>,
    timeline_layout: timeline_model::RowsLayout,
    /// Reused value strings indexed by timeline row, so drawing a frame does
    /// not allocate one `String` per visible sub-row.
    timeline_values: Vec<String>,
    /// Cached timeline header and ruler strings.
    chrome: crate::panels::timeline::ChromeText,
    inspector_layout: InspectLayout,
    editing: Option<Editing>,
    field_error: Option<FieldTarget>,
    /// The field being typed into as the shell last painted it; a change
    /// after the paint (a key, a click that starts typing) asks for a frame.
    painted_editing: Option<Editing>,
    painter: Option<LivePainter>,
    /// Generation whose images the painter has uploaded.
    painter_generation: Option<u64>,
    /// Offscreen accumulation renderer for the motion-blur preview.
    blur: blur::BlurPreview,
    /// Generation whose images the blur preview has uploaded.
    blur_generation: Option<u64>,
    fatal: Rc<RefCell<Option<UiError>>>,
    capture: Capture,
    /// Whether the `--screenshot` capture was queued.
    screenshot_queued: bool,
    control: Option<ControlServer>,
    /// Control requests waiting for a screenshot.
    waiting: Vec<Pending>,
    theme: Theme,
    pointer: Pointer,
    layout: Option<Layout>,
    guides: Vec<Guide>,
    marquee: Option<Rect>,
    pending_pick: Option<motioner_core::Vec2>,
    last_bounds: Option<crate::Bounds>,
    copied_at: Option<Instant>,
    start_playing: bool,
    /// When the first frame is visible and playback waits for the audio device.
    start_play_wait: Option<Instant>,
    quit: bool,
    frames_presented: u64,
    dropped: u64,
    eval_ms: f32,
    last_reload: Option<Instant>,
    started: Instant,
    /// The transport clock of this frame (time since the window opened).
    clock: Duration,
    pixel_ratio: f32,
    revealed: Option<NodeId>,
    revealed_keys: usize,
    /// Space is held: a canvas drag pans instead of picking.
    space_down: bool,
    /// The Space+drag moved, so releasing Space must not toggle playback.
    space_dragged: bool,
    /// Project services, when the application supplied them.
    host: Option<Rc<dyn crate::ProjectHost>>,
    /// Frame and preview mode whose video textures are already uploaded.
    video_last: Option<(Frame, bool)>,
    /// A frame is still being decoded; retry on the next UI frame.
    video_waiting: bool,
    /// Decoded-video bytes reported by the host (the profiler readout).
    video_bytes: usize,
    /// Whether the persistent offscreen UI path was opted into
    /// (`MOTIONER_PERSISTENT_UI=1` or `--persistent-ui`).
    persistent_ui: bool,
    /// Frames whose damage was below the break-even point.
    persistent_frames: u64,
    /// Whether the last frame selected the persistent path.
    persistent_last: bool,
    /// Proxy progress text for the top bar, when a job is running.
    proxy_status: Option<String>,
    /// The start screen, when it is open instead of the editor.
    start: Option<crate::StartScreen>,
    /// The start screen's `GUIMaker` surface (T-GUI-0002), created when the
    /// start screen first paints. Boxed: a `GUIMaker` UI is large, and the app
    /// struct is built and moved on the main thread's stack.
    start_ui: Option<Box<crate::gui::GuiSurface<crate::start::StartMsg>>>,
    /// The editor's app shell (T-GUI-0002 step 2): it lays the editor out and
    /// paints its chrome. Boxed for the same reason as `start_ui`.
    shell_ui: Option<Box<crate::gui::GuiSurface<crate::shell::ShellMsg>>>,
    /// Allocations of the last outline and timeline paint, for the status
    /// readout (only counted with the `alloc-count` feature).
    chrome_allocations: std::cell::Cell<u64>,
    /// Whether the File menu is open.
    menu_open: bool,
    /// Whether the Add Layer menu is open.
    add_menu_open: bool,
    /// Whether the View menu is open.
    view_menu_open: bool,
    /// Whether the pending-overrides list is open.
    overrides_open: bool,
    /// Whether the read-only code panel is open.
    code_open: bool,
    /// The one-time offer to convert existing overrides to code on open.
    bake_offer: bool,
    /// Native window title of the last frame.
    last_title: String,
    /// Whether the title changed and must be pushed to the window.
    title_dirty: bool,
    /// A transient status-bar message.
    toast: Option<(String, crate::shell::ToastTone, Instant)>,
    /// The list the left panel shows.
    left_tab: crate::LeftTab,
    /// Project assets shown in the panel.
    assets: crate::AssetsModel,
    /// Key of the asset imported by the most recent command.
    last_imported: Option<String>,
    /// Whether an operating-system file drag is over the window.
    file_drop_hover: bool,
    /// Bumped when the asset list is rebuilt.
    asset_generation: u64,
    /// A newer backup offered after a crash.
    recovery: Option<crate::RecoveryInfo>,
    /// Last heartbeat of the session lock.
    last_heartbeat: Instant,
    /// Last automatic snapshot.
    last_snapshot: Instant,
    /// Whether the host audio device is currently playing this session.
    audio_started: bool,
    /// Whether a late audio device open was aligned to the transport.
    audio_aligned: bool,
    /// Last frame that played a scrub grain.
    last_scrub_audio: Option<Frame>,
    /// On-disk atlas cache the font workers bake through (prompt 17 S2).
    font_cache: Option<ferrous_font::AtlasCache>,
    /// Faces a worker is baking for the open document, when any.
    font_bakes: Option<crate::font_jobs::FontBakes>,
    /// A worker re-decoding image pixels for proxies that outgrew their
    /// texture (prompt 18 P4).
    image_reloads: Option<crate::image_reload::ImageReloads>,
    /// Keys already requested from the image worker, so a slow decode is not
    /// requested again every frame.
    image_reloads_in_flight: std::collections::HashSet<motioner_core::ImageKey>,
    /// `frame_facts` cached by document revision and view geometry.
    facts_cache: RefCell<Option<(FactsKey, Rc<FrameFacts>)>>,
    /// Batch ranges reused frame to frame, so a panel whose content did not
    /// change is not rebuilt (prompt 18 P6).
    panel_cache: crate::paint::PanelCache,
    /// Inputs the panel cache was last built for; a change starts it over.
    panel_cache_key: Option<PanelCacheKey>,
    /// Damage the chrome reports this frame, kept for the engine to enable a
    /// partial present later (prompt 18 P6).
    ui_target: Option<UiDamageTarget>,
    /// Reused file-name label for the chrome paint, so drawing a frame does
    /// not allocate a `String` for the title bar.
    file_name: String,
    /// Previous wake of the playback chain; the next one is one period later.
    last_playback_wake: Option<Instant>,
    /// Wake chosen for the current frame, so the several scheduling points in
    /// one frame do not advance the chain more than once.
    scheduled_wake: Option<Instant>,
    /// The refresh period of the monitor the window is on (`None` when the
    /// platform does not report it), valid while `display_period_read`.
    display_period: Option<Duration>,
    /// Whether `display_period` was read; cleared when the window moves to
    /// a monitor that may refresh at another rate.
    display_period_read: bool,
}

/// Identity of the inputs of [`PreviewApp::frame_facts`].
type FactsKey = (
    u64, // session generation
    u64, // solo/shy revision
    u64, // fit zoom bits
    u64, // manual zoom bits
    u64, // pan x bits
    u64, // pan y bits
    u32, // canvas x bits
    u32, // canvas y bits
    u32, // canvas width bits
    u32, // canvas height bits
);

/// Inputs that force the per-panel batch cache to start over: a resize, a DPI
/// change or a theme swap.
type PanelCacheKey = (
    u32,                   // window width in physical pixels
    u32,                   // window height in physical pixels
    crate::theme::Metrics, // DPI metrics
    [f32; 4],              // pasteboard (theme anchor)
    [f32; 4],              // accent (theme anchor)
);

/// Damage the chrome reported on the last frame.
///
/// This mirrors the damage contract of `ferrous_ui_render::PersistentUiTarget`
/// (`invalidate`, `invalidate_all`, rectangles in physical pixels, Y-down) so
/// the engine can consume the rectangles once it owns an off-screen UI target.
/// `motioner_ui` does not depend on `ferrous_ui_render` yet; the hand-off asks
/// the engine lane to expose the target through `ferrous_gui` and this type is
/// replaced by it (prompt 18 P6). It reuses its vector, so steady state does
/// not allocate.
#[derive(Default)]
#[allow(dead_code)] // written now, read by the engine's partial-present wiring (P6)
struct UiDamageTarget {
    /// The damage rectangles of the last frame, in physical pixels.
    rects: Vec<Rect>,
    /// Whether the last frame damaged the whole target (first frame, resize or
    /// theme change), so a consumer must repaint everything.
    full: bool,
}

impl UiDamageTarget {
    /// Records one frame's damage, reusing the previous frame's capacity.
    fn record(&mut self, rects: &[Rect], full: bool) {
        self.rects.clear();
        self.rects.extend_from_slice(rects);
        self.full = full;
    }

    /// Marks the whole target damaged (resize or theme change).
    fn invalidate_all(&mut self) {
        self.rects.clear();
        self.full = true;
    }
}

/// Bytes attributed to each memory owner at exit (`memory-owners {json}`).
///
/// The counts and byte estimates let the P7 harness tell which owner grows
/// with the layer count. The document and plan estimates use the item/node
/// sizes; the panel cache and the render plan additionally report their real
/// allocated bytes through the cross-lane helpers
/// `PanelCache::byte_size()` and `RenderPlan::arena_bytes()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct MemoryOwners {
    document_nodes: u64,
    document_bytes_estimate: u64,
    plan_items: u64,
    plan_bytes_estimate: u64,
    panel_batches: u64,
    panel_bytes_estimate: u64,
    video_cache_bytes: u64,
    image_cpu_bytes: u64,
    persistent_ui: bool,
    persistent_ui_frames: u64,
}

impl MemoryOwners {
    fn to_json(self) -> String {
        let mut json = crate::Json::new();
        json.begin_object();
        json.key("document_nodes").int(as_i64(self.document_nodes));
        json.key("document_bytes_estimate")
            .int(as_i64(self.document_bytes_estimate));
        json.key("plan_items").int(as_i64(self.plan_items));
        json.key("plan_bytes_estimate")
            .int(as_i64(self.plan_bytes_estimate));
        json.key("panel_batches").int(as_i64(self.panel_batches));
        json.key("panel_bytes_estimate")
            .int(as_i64(self.panel_bytes_estimate));
        json.key("video_cache_bytes")
            .int(as_i64(self.video_cache_bytes));
        json.key("image_cpu_bytes")
            .int(as_i64(self.image_cpu_bytes));
        json.key("persistent_ui").boolean(self.persistent_ui);
        json.key("persistent_ui_frames")
            .int(as_i64(self.persistent_ui_frames));
        json.end_object();
        json.finish()
    }
}

/// Saturating conversion for the JSON writer.
fn as_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// `FERROUS_TRACE_FRAMES=1` (the harness) or `MOTIONER_MEMORY_REPORT=1`
/// (`--memory-report`) asks the window for the owner report at exit.
fn memory_report_enabled() -> bool {
    std::env::var("FERROUS_TRACE_FRAMES").is_ok_and(|value| value == "1")
        || std::env::var("MOTIONER_MEMORY_REPORT").is_ok_and(|value| value == "1")
}

impl PreviewApp {
    #[allow(clippy::too_many_lines)] // one struct literal; the fields are the window's state
    pub(crate) fn new(
        editor: Editor,
        options: PreviewOptions,
        control: Option<ControlServer>,
        fatal: Rc<RefCell<Option<UiError>>>,
        title: String,
    ) -> Self {
        let start_playing = !options.paused && options.start.is_none();
        let exit_deadline = options
            .exit_after_seconds
            .map(|seconds| Instant::now() + Duration::from_secs_f64(seconds.max(0.0)));
        let host = options.host.clone();
        let start = options.start.clone();
        let title_dirty = start.is_none();
        let panel_tab = options.panel_tab;
        let recovery = if start.is_none() {
            host.as_ref().and_then(|host| {
                let path = editor.session().path();
                let recovery = host.recovery(path);
                host.begin_session(path);
                recovery
            })
        } else {
            None
        };
        let fonts = options.fonts.clone();
        // The start screen opens without a document, so it starts with no
        // composition faces; opening a project replaces both sets (prompt 17
        // S2). An empty set allocates nothing.
        let blur_fonts = fonts.clone().unwrap_or_default();
        let mut app = Self {
            editor,
            waker: None,
            watch_worker: None,
            exit_deadline,
            options,
            fonts,
            timeline_layout: timeline_model::RowsLayout {
                rows: Vec::new(),
                height: 0.0,
            },
            timeline_values: Vec::new(),
            chrome: crate::panels::timeline::ChromeText::default(),
            inspector_layout: InspectLayout {
                items: Vec::new(),
                height: 0.0,
            },
            editing: None,
            field_error: None,
            painted_editing: None,
            painter: None,
            painter_generation: None,
            blur: blur::BlurPreview::new(blur_fonts),
            blur_generation: None,
            fatal,
            capture: Capture::default(),
            screenshot_queued: false,
            control,
            waiting: Vec::new(),
            theme: Theme::dark(),
            pointer: Pointer::new(),
            layout: None,
            guides: Vec::new(),
            marquee: None,
            pending_pick: None,
            last_bounds: None,
            copied_at: None,
            start_playing,
            start_play_wait: None,
            quit: false,
            frames_presented: 0,
            dropped: 0,
            eval_ms: 0.0,
            last_reload: None,
            started: Instant::now(),
            clock: Duration::ZERO,
            pixel_ratio: 0.0,
            revealed: None,
            revealed_keys: 0,
            space_down: false,
            space_dragged: false,
            host,
            video_last: None,
            video_waiting: false,
            video_bytes: 0,
            persistent_ui: motioner_render::persistent_ui_opt_in(),
            persistent_frames: 0,
            persistent_last: false,
            proxy_status: None,
            start,
            start_ui: None,
            shell_ui: None,
            chrome_allocations: std::cell::Cell::new(0),
            menu_open: false,
            add_menu_open: false,
            view_menu_open: false,
            overrides_open: false,
            code_open: false,
            bake_offer: false,
            last_title: title,
            title_dirty,
            toast: None,
            left_tab: panel_tab.unwrap_or_default(),
            assets: crate::AssetsModel::default(),
            last_imported: None,
            file_drop_hover: false,
            asset_generation: 0,
            recovery,
            last_heartbeat: Instant::now(),
            last_snapshot: Instant::now(),
            audio_started: false,
            audio_aligned: false,
            last_scrub_audio: None,
            font_cache: ferrous_font::AtlasCache::from_config(&crate::window::font_cache_config()),
            font_bakes: None,
            image_reloads: None,
            image_reloads_in_flight: std::collections::HashSet::new(),
            facts_cache: RefCell::new(None),
            panel_cache: crate::paint::PanelCache::new(),
            panel_cache_key: None,
            ui_target: None,
            file_name: String::new(),
            last_playback_wake: None,
            scheduled_wake: None,
            display_period: None,
            display_period_read: false,
        };
        app.start_font_bakes();
        app
    }

    /// Starts baking the faces the open document uses (prompt 17 S2).
    ///
    /// The worker runs while the engine initialises the device; every face it
    /// finishes is uploaded on the next frame. A face the frame needs before
    /// the worker is done is registered by `paint` instead, so this is only a
    /// latency optimisation.
    fn start_font_bakes(&mut self) {
        self.font_bakes = None;
        let Some(fonts) = self.fonts.as_ref() else {
            return;
        };
        let Some(document) = self.editor.session().document() else {
            return;
        };
        self.font_bakes =
            crate::font_jobs::FontBakes::spawn(document, fonts, self.font_cache.clone());
    }

    /// Starts (or restarts) the background watcher for external edits.
    ///
    /// It exists because an on-demand window has no frame loop to poll the
    /// file: the watcher sleeps and wakes the loop when the program or the
    /// overrides file changes on disk.
    fn start_watch_worker(&mut self) {
        self.watch_worker = None;
        let Some(waker) = self.waker.clone() else {
            return;
        };
        if self.editor.session().document().is_none() {
            return;
        }
        self.watch_worker = WatchWorker::start(
            self.editor.session().path(),
            self.editor.session().overrides_path(),
            waker,
        );
    }

    /// Starts a worker to re-decode the image proxies the last paint missed.
    ///
    /// The painter draws its resident (lower-resolution) texture meanwhile, so
    /// this is a latency optimisation for a zoom-in, never a correctness
    /// requirement. One worker runs at a time; a key already in flight is not
    /// requested again.
    fn start_image_reloads(&mut self, _ctx: &mut AppContext<'_>) {
        if self.image_reloads.is_some() || self.options.hidden_window {
            return;
        }
        let Some(painter) = self.painter.as_ref() else {
            return;
        };
        // A dynamic key is a live video frame; the worker only decodes project
        // images. The painter already filters it out of `missing`, and the
        // failed-key cache there keeps a doomed key from being requested
        // again, so this is only a defensive filter.
        let missing: Vec<motioner_core::ImageKey> = painter
            .missing_image_pixels()
            .iter()
            .copied()
            .filter(|key| !self.image_reloads_in_flight.contains(key))
            .filter(|key| !painter.is_dynamic_image(key))
            .collect();
        if missing.is_empty() {
            return;
        }
        let Some(host) = self.host() else {
            return;
        };
        let path = self.editor.session().path().to_path_buf();
        let Some(resolver) = host.image_worker(&path) else {
            return;
        };
        let waker = self.waker.clone().unwrap_or_default();
        let Some(reloads) =
            crate::image_reload::ImageReloads::spawn(resolver, missing.clone(), waker)
        else {
            return;
        };
        self.image_reloads_in_flight.extend(missing);
        self.image_reloads = Some(reloads);
    }

    /// Installs the pixels the image worker decoded.
    ///
    /// Returns whether the worker is still running, so the caller can schedule
    /// a short wake instead of a continuous loop.
    fn poll_image_reloads(&mut self) -> bool {
        let (done, pending) = match self.image_reloads.as_mut() {
            Some(reloads) => reloads.poll(),
            None => return false,
        };
        if !done.is_empty() && self.painter.is_none() {
            self.reset_image_reloads();
            return false;
        }
        if !done.is_empty() {
            if let Some(painter) = self.painter.as_mut() {
                for reload in done {
                    self.image_reloads_in_flight.remove(&reload.key);
                    let Some(image) = reload.image else {
                        // The source could not be recovered: keep the resident
                        // texture and record the key as failed so the next paint
                        // does not request (and spawn a worker for) it again.
                        painter.mark_image_reload_failed(reload.key);
                        continue;
                    };
                    painter.set_image(motioner_render::ImageData {
                        key: reload.key,
                        width: image.asset.width,
                        height: image.asset.height,
                        rgba8: image.rgba8,
                        revision: 0,
                    });
                }
            }
        }
        if !pending {
            // The worker finished every key it was given; nothing is in flight,
            // so the caller must not keep re-arming the short wake.
            self.reset_image_reloads();
        }
        pending
    }

    /// Drops the current re-decode worker and its bookkeeping.
    ///
    /// Dropping the receiver stops a worker that is still running (its next
    /// send fails), and the painter's own failure cache is cleared when its
    /// image set is replaced. Call this whenever the image set is replaced so
    /// keys from the old document can never suppress the new ones.
    fn reset_image_reloads(&mut self) {
        self.image_reloads = None;
        self.image_reloads_in_flight.clear();
    }

    /// Uploads the atlases the worker finished, on the frame thread.
    ///
    /// Returns whether the worker is still baking, so the caller can schedule
    /// a short wake instead of a continuous loop.
    fn poll_font_bakes(&mut self, ctx: &mut AppContext<'_>) -> bool {
        let (done, pending) = match self.font_bakes.as_ref() {
            Some(bakes) => bakes.poll(),
            None => return false,
        };
        if done.is_empty() {
            return pending;
        }
        let renderer = ctx.render.renderer_mut();
        let mut errors = Vec::new();
        {
            let Some(painter) = self.painter.as_mut() else {
                return pending;
            };
            for face in done {
                let _span = ferrous_engine::startup::span_with(|| {
                    format!("motioner: font upload {} {}", face.family, face.weight)
                });
                if let Err(error) =
                    painter.add_baked_face(renderer, &face.family, face.weight, face.atlas)
                {
                    errors.push(error.to_string());
                }
            }
        }
        for message in errors {
            self.report(&message);
        }
        pending
    }

    /// Resets the per-frame playback pacing state.
    ///
    /// `scheduled_wake` memoises the wake of the current frame for the several
    /// scheduling points below; the wake chain restarts when playback stops.
    fn begin_frame_timing(&mut self) {
        self.scheduled_wake = None;
        if !self.editor.transport().is_playing() {
            self.last_playback_wake = None;
        }
    }

    /// Schedules the wakes that keep the window correct while it is idle:
    /// playback, a device that is still opening, an animation pulse, a
    /// debounced write and the session heartbeat.
    fn schedule_idle_work(&mut self, ctx: &mut AppContext<'_>) {
        let now = Instant::now();
        if self.editing != self.painted_editing {
            ctx.request_redraw();
        }
        if self.editor.transport().is_playing() {
            // Pace the loop on the composition's own frame boundary against
            // the presentation clock, not a fixed 16 ms budget: 60 fps content
            // presents at 60 fps, and an occluded window still waits at least
            // one frame period instead of spinning.
            if !self.display_period_read {
                self.display_period = display_period(ctx);
                self.display_period_read = true;
            }
            ctx.redraw_at(self.playback_deadline(now));
        }
        if self.start_playing || (self.audio_started && !self.audio_aligned) {
            ctx.redraw_at(now + Duration::from_millis(50));
        }
        if self
            .last_reload
            .is_some_and(|at| at.elapsed() < RELOAD_PULSE)
            || self.copied_at.is_some_and(|at| at.elapsed() < COPIED_PULSE)
        {
            ctx.redraw_at(now + FRAME_BUDGET);
        }
        // Wake once when the toast expires, so it leaves without input.
        if let Some((_, _, at)) = &self.toast {
            let until = *at + TOAST_TIME;
            if until > now {
                ctx.redraw_at(until);
            }
        }
        // A frame limit is checked by the next `update`; on-demand mode must
        // ask for that next frame or a `--exit-after-frames 1` run would
        // present once and then sleep forever. While playing, the playback
        // deadline above already supplies that wake, so a 16 ms timer must not
        // undercut the composition's own pacing.
        if !self.editor.transport().is_playing()
            && self
                .options
                .exit_after_frames
                .is_some_and(|limit| self.frames_presented < limit)
        {
            ctx.redraw_at(now + FRAME_BUDGET);
        }
        if self.options.hidden_window {
            // A never-shown swapchain can block after the first frame; hidden
            // benchmark runs only need that frame and the exit deadline.
            return;
        }
        if self.editor.session().has_pending_overrides() {
            if let Some(due) = self.editor.session().overrides_due() {
                ctx.redraw_at(due);
            }
        }
        if self.start.is_none() && self.editor.session().document().is_some() {
            let heartbeat = self.last_heartbeat + Duration::from_secs(30);
            let snapshot = self.last_snapshot + Duration::from_mins(2);
            let next = heartbeat.min(snapshot);
            if next > now {
                ctx.redraw_at(next);
            }
        }
    }

    /// The wake that presents the composition's next frame.
    ///
    /// The cadence is anchored on the previous wake, not on "now + period": the
    /// time a frame spends drawing and presenting is absorbed by the next
    /// target, so 60 fps content keeps a 16.667 ms cadence even when a frame
    /// takes 2 ms. A boundary computed from the transport anchor is wrong here
    /// because the audio path re-anchors the transport to the audio clock
    /// (measured: 97 fps on 60 fps content). If a frame overruns the period, or
    /// playback just resumed, the chain restarts from `now` so an occluded
    /// window does not burst to catch up.
    fn playback_deadline(&mut self, now: Instant) -> Instant {
        if let Some(at) = self.scheduled_wake {
            return at;
        }
        // The chrome (playhead, readouts) presents at the monitor's rate when
        // it is faster than the composition's: a 144 Hz display shows 144 UI
        // frames a second. Vsync paces the presents; the wake keeps an
        // occluded window from spinning.
        let mut period = playback_period(self.editor.transport().frame_rate());
        if let Some(display) = self.display_period {
            period = period.min(display);
        }
        // Continue the chain unless the loop is a full period late (a stall or
        // a resume), which would otherwise make it render a burst to catch up.
        let target = match self.last_playback_wake {
            Some(previous) if now.saturating_duration_since(previous) < period => previous + period,
            _ => now + period,
        };
        self.last_playback_wake = Some(target);
        self.scheduled_wake = Some(target);
        target
    }

    fn scale(&self, ctx: &AppContext<'_>) -> f32 {
        self.options
            .ui_scale
            .unwrap_or(ctx.window.scale_factor() as f32)
    }

    fn frame(&self) -> Frame {
        self.editor.frame()
    }

    // ---- commands --------------------------------------------------------

    /// Runs a command for the user and applies its effect. Returns whether it
    /// succeeded; a failed gesture command simply does nothing.
    fn run(&mut self, command: &Command) -> bool {
        match self.editor.execute(command, self.clock) {
            Ok(outcome) => {
                self.record_trace(&command.to_text());
                if matches!(command, Command::Bake(_)) {
                    // "N baked, M left" and any refusal reason.
                    self.toast = Some((
                        outcome.summary.clone(),
                        crate::shell::ToastTone::Done,
                        Instant::now(),
                    ));
                }
                self.apply_effect(outcome.effect);
                true
            }
            Err(_) => false,
        }
    }

    fn apply_effect(&mut self, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Quit => self.quit = true,
            Effect::Reloaded => self.reloaded(),
            Effect::Copy(text) => {
                crate::clipboard::copy(&text);
                self.copied_at = Some(Instant::now());
            }
            Effect::SaveAs(destination) => self.save_as(Some(destination)),
            Effect::CloseProject => self.close_project(),
            Effect::OpenProject(path) => self.open_composition(&path),
            Effect::NewProject(request) => self.create_project(&request),
            Effect::ImportAsset(path) => self.import_assets(&path),
            Effect::RemoveAsset(key) => self.remove_asset(&key),
            Effect::RenameAsset { key, name } => self.rename_asset(&key, &name),
            Effect::PlaceAsset { key, frame, pos } => self.place_asset(&key, frame, pos),
            Effect::RemoveUnusedAssets => self.remove_unused_assets(),
            Effect::RestoreBackup => self.restore_backup(),
            Effect::DismissRecovery => self.recovery = None,
            Effect::EditModeChanged { overrides } => self.save_edit_mode(overrides),
            Effect::ShowCode { on } => self.code_open = on,
            Effect::ShowOverrides { on } => self.overrides_open = on,
        }
    }

    /// Painter caches and canvas bounds are stale after a reload.
    fn reloaded(&mut self) {
        if let Some(painter) = self.painter.as_mut() {
            painter.clear_cache();
        }
        // Prompt 17 S2: the new document may use other faces.
        self.start_font_bakes();
        self.last_reload = Some(Instant::now());
        self.last_bounds = None;
    }

    /// The identity of an outline row's node.
    fn row_id(&self, row: usize) -> Option<String> {
        let node = self.editor.outline().get(row)?.node;
        Some(self.editor.node_identity(node))
    }

    // ---- layouts and scrolling -------------------------------------------

    fn scroll_px(&self, panel: PanelId) -> f32 {
        let scale = self.layout.map_or(1.0, |l| l.metrics.scale);
        self.editor.view().scroll(panel) as f32 * scale
    }

    fn set_scroll_px(&mut self, panel: PanelId, px: f32) {
        let scale = self.layout.map_or(1.0, |l| l.metrics.scale).max(1e-3);
        self.editor
            .view_mut()
            .set_scroll(panel, f64::from(px / scale));
    }

    fn layout_inspector(&mut self) {
        let (Some(layout), Some(surface)) = (self.layout, self.shell_ui.as_ref()) else {
            return;
        };
        self.inspector_layout = crate::inspector_view::read_layout(
            surface.ui(),
            layout.metrics.scale,
            self.editor.inspector(),
        );
        // Content can shrink (another selection, fewer keys): keep the
        // scroll inside the new range; the next paint applies it.
        let max = (self.inspector_layout.height - layout.inspector.body.h).max(0.0);
        if self.scroll_px(PanelId::Inspector) > max + 0.5 {
            self.set_scroll_px(PanelId::Inspector, max);
        }
    }

    fn layout_timeline(&mut self) {
        let Some(layout) = self.layout else {
            return;
        };
        let scroll = self.scroll_px(PanelId::Timeline);
        timeline_model::layout_into(
            self.editor.timeline(),
            &layout,
            scroll,
            &mut self.timeline_layout,
        );
    }

    /// The status bar's left side: a crash backup, the first error or
    /// warning, or the all-clear.
    fn status_line(&self) -> crate::shell::StatusLine {
        use crate::shell::StatusLine;
        let session = self.editor.session();
        let diagnostics = session.diagnostics();
        let warnings = session.warnings();
        let more = |count: usize| {
            if count > 1 {
                format!("   (+{} more)", count - 1)
            } else {
                String::new()
            }
        };
        if let Some(recovery) = self.recovery.as_ref() {
            StatusLine::Recovery(format!(
                "Crash detected: backup {} ({}) is newer",
                recovery.name, recovery.detail
            ))
        } else if let Some(first) = diagnostics.first() {
            StatusLine::Error(format!("{first}{}", more(diagnostics.len())))
        } else if let Some(first) = warnings.first() {
            StatusLine::Warning(format!("{first}{}", more(warnings.len())))
        } else if session.document().is_some() {
            StatusLine::Clean
        } else {
            StatusLine::Loading
        }
    }

    /// The status bar's performance readout.
    fn status_readout(&self, ctx: &AppContext<'_>) -> String {
        use std::fmt::Write as _;
        let mut readout = format!(
            "Eval {:.2} ms   \u{00b7}   UI {:.0} fps   \u{00b7}   Dropped {}",
            self.eval_ms, ctx.time.fps, self.dropped
        );
        if crate::alloc::enabled() {
            let _ = write!(
                &mut readout,
                "   \u{00b7}   Alloc {}",
                self.chrome_allocations.get()
            );
        }
        if self.editor.motion_blur_preview() && self.blur.last_ms() > 0.0 {
            let _ = write!(
                &mut readout,
                "   \u{00b7}   Blur {:.0} ms",
                self.blur.last_ms()
            );
        }
        if self.video_bytes > 0 {
            let _ = write!(
                &mut readout,
                "   \u{00b7}   Video {:.0} MB",
                self.video_bytes as f64 / (1024.0 * 1024.0)
            );
        }
        readout
    }

    /// Everything the shell shows, from the editor's state. The zoom comes
    /// from the last painted frame's facts.
    fn shell_model(&self, ctx: &AppContext<'_>, scale: f32) -> crate::shell::ShellModel {
        use crate::shell::ShellModel;
        let session = self.editor.session();
        let file_name = session
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("untitled")
            .to_owned();
        let document = session.document();
        let pills = document.map(|document| {
            let comp = document.composition();
            let rate = comp.frame_rate();
            let fps = if rate.denominator() == 1 {
                format!("{} fps", rate.numerator())
            } else {
                format!("{:.3} fps", rate.as_f64())
            };
            let seconds = comp.duration() as f64 / rate.as_f64();
            [
                format!("{} \u{00d7} {}", comp.width(), comp.height()),
                fps,
                format!("{seconds:.1} s"),
            ]
        });
        // The canvas viewport of the last layout: the zoom does not depend on
        // the shell's own geometry beyond the canvas size it already had.
        let zoom = self
            .layout
            .as_ref()
            .and_then(|layout| canvas::viewport(session, self.editor.view(), layout))
            .map_or_else(
                || "\u{2014}".to_owned(),
                |view| format!("{:.0}%", view.scale * 100.0),
            );
        let diagnostics = session.diagnostics();
        let status = self.status_line();
        let readout = self.status_readout(ctx);
        let overrides = self.editor.session().overrides().len();
        let (w, h) = (
            ctx.window_size.0 as f32 / scale,
            ctx.window_size.1 as f32 / scale,
        );
        ShellModel {
            file_name,
            file_state: if diagnostics.is_empty() {
                crate::shell::FileState::Ok
            } else {
                crate::shell::FileState::Error
            },
            reload_pulse: self.last_reload.map_or(0.0, |at| {
                1.0 - (at.elapsed().as_secs_f32() / RELOAD_PULSE.as_secs_f32()).min(1.0)
            }),
            pills,
            motion_blur: self.editor.motion_blur_preview(),
            proxy: self.proxy_status.clone(),
            overrides: (overrides > 0).then_some((overrides, self.overrides_open)),
            snap: self.editor.view().snap,
            safe_area: self.editor.view().safe_area,
            zoom,
            open_menu: if self.menu_open {
                crate::shell::OpenMenu::File
            } else if self.view_menu_open {
                crate::shell::OpenMenu::View
            } else {
                crate::shell::OpenMenu::None
            },
            status,
            readout,
            sizes: crate::shell::clamp_sizes(w, h, self.editor.view().sizes),
            left: self.left_header(),
            inspector: crate::inspector_view::InspectorState {
                model: self.editor.inspector_shared(),
                editing: self.editing.clone(),
                field_error: self.field_error,
                copied: self.copied_at.is_some_and(|at| at.elapsed() < COPIED_PULSE),
                kind_icon: self
                    .editor
                    .selected_row()
                    .and_then(|row| self.editor.outline().get(row))
                    .map(|row| crate::icons::for_kind(row.kind)),
            },
            toast: self
                .toast
                .as_ref()
                .filter(|(_, _, at)| at.elapsed() < TOAST_TIME)
                .map(|(message, tone, _)| (message.clone(), *tone)),
        }
    }

    /// The left panel header's state.
    fn left_header(&self) -> crate::shell::LeftHeader {
        let editing = self
            .editing
            .as_ref()
            .filter(|editing| matches!(editing.target, FieldTarget::Filter));
        let filter = editing.map_or_else(
            || TextEdit::new(self.editor.filter()),
            |editing| editing.editor.clone(),
        );
        crate::shell::LeftHeader {
            tab: self.left_tab,
            add_menu_open: self.add_menu_open,
            show_shy: self.editor.show_shy(),
            filter: filter.with_placeholder("Filter"),
            filter_focused: editing.is_some(),
            count: self
                .editor
                .session()
                .document()
                .is_some()
                .then(|| self.editor.outline().len().to_string()),
            asset_view: self.assets.view(),
        }
    }

    /// Applies one message from the shell's controls.
    fn on_shell(&mut self, message: crate::shell::ShellMsg) {
        use crate::shell::ShellMsg;
        match message {
            ShellMsg::ToggleFileMenu => {
                self.menu_open = !self.menu_open;
                self.view_menu_open = false;
                self.add_menu_open = false;
            }
            ShellMsg::ToggleViewMenu => {
                self.view_menu_open = !self.view_menu_open;
                self.menu_open = false;
                self.add_menu_open = false;
            }
            ShellMsg::File(action) => {
                self.menu_open = false;
                self.dispatch_menu(action);
            }
            ShellMsg::View(action) => self.dispatch_view(action),
            ShellMsg::Snap => {
                let on = !self.editor.view().snap;
                self.run(&Command::Snap(on));
            }
            ShellMsg::SafeArea => {
                let on = !self.editor.view().safe_area;
                self.run(&Command::SafeArea(on));
            }
            ShellMsg::ZoomFit => {
                self.run(&Command::ZoomFit);
            }
            ShellMsg::Overrides => {
                if !self.editor.session().overrides().is_empty() {
                    self.overrides_open = !self.overrides_open;
                }
            }
            ShellMsg::Restore => {
                self.run(&Command::RestoreBackup);
            }
            ShellMsg::Dismiss => {
                self.run(&Command::DismissRecovery);
            }
            ShellMsg::LeftTab(tab) => {
                self.left_tab = tab;
                self.add_menu_open = false;
            }
            ShellMsg::ToggleAddMenu => {
                self.add_menu_open = !self.add_menu_open;
                self.menu_open = false;
                self.view_menu_open = false;
            }
            ShellMsg::Add(kind) => {
                self.add_menu_open = false;
                let after = self
                    .editor
                    .selected()
                    .map(|node| self.editor.node_identity(node));
                self.run(&kind.command(after));
            }
            ShellMsg::ShowShy => {
                let on = !self.editor.show_shy();
                self.run(&Command::ShowShy(on));
            }
            ShellMsg::FocusFilter => self.begin_edit(FieldTarget::Filter),
            ShellMsg::Import => {
                self.run(&Command::ImportAsset {
                    path: String::new(),
                });
            }
            ShellMsg::AssetView(view) => self.assets.view = Some(view),
            ShellMsg::RemoveUnused => {
                self.run(&Command::RemoveUnusedAssets);
            }
            ShellMsg::DismissToast => self.toast = None,
        }
    }

    fn relayout(&mut self, ctx: &mut AppContext<'_>) -> Layout {
        // T-GUI-0002 step 2: the `GUIMaker` shell lays the editor out; the
        // layout is read back from its keyed areas and controls.
        let scale = self.scale(ctx);
        let model = self.shell_model(ctx, scale);
        let inspector_scroll = self.editor.view().scroll(PanelId::Inspector) as f32;
        self.painted_editing.clone_from(&self.editing);
        let surface = self.shell_ui.get_or_insert_with(|| {
            Box::new(crate::gui::GuiSurface::new(crate::theme::ui_theme()).without_wheel())
        });
        surface.resize(ctx.window_size, scale);
        // The editor owns the inspector's scroll (the wheel, `scroll`, reveal).
        surface.set_scroll(crate::inspector_view::BODY_KEY, inspector_scroll);
        let messages = surface.paint(&crate::shell::view(&model), ctx);
        if !messages.is_empty() {
            // A control changed the editor (a menu opened, a toggle flipped):
            // apply it, then paint the shell once more with the new state.
            for message in messages {
                self.on_shell(message);
            }
            let model = self.shell_model(ctx, scale);
            let inspector_scroll = self.editor.view().scroll(PanelId::Inspector) as f32;
            self.painted_editing.clone_from(&self.editing);
            if let Some(surface) = self.shell_ui.as_mut() {
                surface.set_scroll(crate::inspector_view::BODY_KEY, inspector_scroll);
                let _ = surface.paint(&crate::shell::view(&model), ctx);
            }
            ctx.request_redraw();
        }
        let Some(surface) = self.shell_ui.as_ref() else {
            unreachable!("the shell surface was just created");
        };
        let rects = crate::shell::ShellRects::read(surface.ui(), scale);
        let layout = Layout::from_shell(&rects, scale);
        self.layout = Some(layout);
        self.layout_inspector();
        self.layout_timeline();
        layout
    }

    // ---- text fields -------------------------------------------------------

    fn begin_edit(&mut self, target: FieldTarget) {
        let text = self.editor.field_text(target);
        self.field_error = None;
        self.editing = Some(Editing {
            target,
            editor: TextEdit::select_all(text),
            invalid: false,
        });
    }

    fn commit_edit(&mut self) {
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let target = editing.target;
        let command = self.editor.field_command(target, editing.editor.text());
        if command.is_some_and(|command| self.run(&command)) {
            self.editing = None;
            self.field_error = None;
        } else {
            if let Some(editing) = self.editing.as_mut() {
                editing.invalid = true;
            }
            self.field_error = Some(target);
        }
    }

    fn cancel_edit(&mut self) {
        self.editing = None;
        self.field_error = None;
    }

    // ---- keyboard ----------------------------------------------------------

    #[allow(clippy::too_many_lines)] // every keyboard gesture, one readable table
    fn handle_keys(&mut self, ctx: &AppContext<'_>) {
        if self.editing.is_some() {
            self.space_down = false;
            self.space_dragged = false;
            self.handle_edit_keys(ctx);
            return;
        }
        // A Space tap toggles playback on release; Space+drag pans instead.
        if ctx.input.just_pressed(KeyCode::Space) {
            self.space_down = true;
            self.space_dragged = false;
        }
        if ctx.input.just_released(KeyCode::Space) {
            if self.space_down && !self.space_dragged {
                self.run(&Command::TogglePlay);
            }
            self.space_down = false;
            self.space_dragged = false;
        }
        let modifiers = modifiers(ctx);
        if self.left_tab == crate::LeftTab::Assets
            && ctx.input.just_pressed(KeyCode::Delete)
            && self.assets.selected_asset().is_some()
        {
            if let Some(asset) = self.assets.selected_asset() {
                let key = asset.key.clone();
                self.run(&Command::RemoveAsset { key });
            }
            return;
        }
        if modifiers.ctrl {
            if ctx.input.just_pressed(KeyCode::KeyS) {
                if modifiers.shift {
                    self.save_as(None);
                } else {
                    self.run(&Command::Save);
                }
                return;
            }
            if ctx.input.just_pressed(KeyCode::KeyN) {
                self.dispatch_menu(crate::MenuAction::New);
                return;
            }
            if ctx.input.just_pressed(KeyCode::KeyO) {
                self.dispatch_menu(crate::MenuAction::Open);
                return;
            }
            if ctx.input.just_pressed(KeyCode::KeyD) {
                if let Some(id) = self.selected_identity() {
                    self.run(&Command::DuplicateLayer { id });
                }
                return;
            }
            if ctx.input.just_pressed(KeyCode::KeyB) {
                self.code_open = !self.code_open;
                return;
            }
            if ctx.input.just_pressed(KeyCode::KeyE) {
                self.dispatch_view(crate::layout::ViewAction::EditMode);
                return;
            }
            if ctx.input.just_pressed(KeyCode::KeyG) {
                if let Some(id) = self.selected_identity() {
                    let command = if modifiers.shift {
                        Command::UngroupLayer { id }
                    } else {
                        Command::GroupLayers {
                            ids: vec![id],
                            name: None,
                        }
                    };
                    self.run(&command);
                }
                return;
            }
            // Ctrl+Down / Ctrl+Up move the selected top-level layer forward or
            // backward (the engine has no bracket key codes).
            if ctx.input.just_pressed(KeyCode::ArrowDown)
                || ctx.input.just_pressed(KeyCode::ArrowUp)
            {
                let delta = if ctx.input.just_pressed(KeyCode::ArrowDown) {
                    1
                } else {
                    -1
                };
                self.reorder_selected(delta);
                return;
            }
        }
        // Delete removes the selected layer when no key is selected (the
        // timeline keeps Delete for keys).
        if ctx.input.just_pressed(KeyCode::Delete) && self.editor.selected_keys().is_empty() {
            if let Some(id) = self.selected_identity() {
                self.run(&Command::DeleteLayer { id });
                return;
            }
        }
        let toggles = Toggles {
            looping: self.editor.transport().looping(),
            safe_area: self.editor.view().safe_area,
            only_animated: self.editor.only_animated(),
        };
        for key in SHORTCUT_KEYS {
            if ctx.input.just_pressed(key) {
                if let Some(command) = command_for(key, modifiers, toggles) {
                    self.run(&command);
                    break;
                }
            }
        }
    }

    /// The identity of the selected layer, when one is selected.
    fn selected_identity(&self) -> Option<String> {
        self.editor
            .selected()
            .map(|node| self.editor.node_identity(node))
    }

    /// Moves the selected top-level layer by `delta` sibling positions
    /// (Ctrl+] / Ctrl+[).
    fn reorder_selected(&mut self, delta: i64) {
        let Some(row) = self.editor.selected_row() else {
            return;
        };
        let outline = self.editor.outline();
        if outline.get(row).map(|row| row.depth) != Some(0) {
            return;
        }
        let roots: Vec<&str> = outline
            .iter()
            .filter(|row| row.depth == 0)
            .map(|row| row.identity.as_str())
            .collect();
        let Some(id) = self.selected_identity() else {
            return;
        };
        let Some(current) = roots.iter().position(|identity| *identity == id) else {
            return;
        };
        let last = roots.len().saturating_sub(1);
        let to = if delta < 0 {
            current.saturating_sub(1)
        } else {
            (current + 1).min(last)
        };
        if to == current {
            return;
        }
        self.run(&Command::ReorderLayer { id, to });
    }

    fn handle_edit_keys(&mut self, ctx: &AppContext<'_>) {
        let shift = modifiers(ctx).shift;
        let ctrl = modifiers(ctx).ctrl;
        let key = [
            (KeyCode::Backspace, EditKey::Backspace),
            (KeyCode::Delete, EditKey::Delete),
            (KeyCode::ArrowLeft, EditKey::Left),
            (KeyCode::ArrowRight, EditKey::Right),
            (KeyCode::Home, EditKey::Home),
            (KeyCode::End, EditKey::End),
            (KeyCode::Enter, EditKey::Commit),
            (KeyCode::Escape, EditKey::Cancel),
        ]
        .into_iter()
        .find(|(code, _)| ctx.input.just_pressed(*code))
        .map(|(_, key)| key)
        .or_else(|| (ctrl && ctx.input.just_pressed(KeyCode::KeyA)).then_some(EditKey::SelectAll));
        match key {
            Some(EditKey::Commit) => self.commit_edit(),
            Some(EditKey::Cancel) => self.cancel_edit(),
            Some(key) => {
                if let Some(editing) = self.editing.as_mut() {
                    editing.editor.key(key, shift);
                    editing.invalid = false;
                    self.field_error = None;
                }
            }
            None => {}
        }
        if let Some(editing) = self.editing.as_mut() {
            for ch in ctx.input.typed_chars() {
                if !ch.is_control() {
                    editing.editor.insert_char(*ch);
                    editing.invalid = false;
                    self.field_error = None;
                }
            }
        }
    }

    // ---- control endpoint ----------------------------------------------------

    /// Answers control requests without blocking the frame.
    fn poll_control(&mut self) {
        let Some(server) = self.control.as_ref() else {
            return;
        };
        for pending in server.poll() {
            match pending.request.clone() {
                Ok(Request::Command(command)) => {
                    // Prompt 18 P6: a control command is input too; the scrub
                    // benchmark drives `seek` through the endpoint, and this is
                    // the instant its presented frame answers.
                    ferrous_core::frame_trace::record_input(Instant::now());
                    let result = self.editor.execute(&command, self.clock);
                    match result {
                        Ok(outcome) => {
                            // An edit reports its diff and strategies as the
                            // same JSON `motioner edit --dry-run` prints; a
                            // view command keeps the short summary.
                            match self.editor.commit_json(&outcome) {
                                Some(json) => pending.reply_ok_json(&json),
                                None => pending.reply_ok_summary(&outcome.summary),
                            }
                            self.record_trace(&command.to_text());
                            self.apply_effect(outcome.effect);
                        }
                        Err(error) => pending.reply_error(&error),
                    }
                }
                Ok(Request::State) => pending.reply_ok_json(&self.editor.state_json()),
                Ok(Request::Query { node }) => match self.editor.query_json(node.as_deref()) {
                    Ok(json) => pending.reply_ok_json(&json),
                    Err(error) => pending.reply_error(&error),
                },
                Ok(Request::Screenshot(path)) => {
                    self.capture.request(path);
                    self.waiting.push(pending);
                }
                Err(error) => pending.reply_error(&error),
            }
        }
    }

    /// Consumes finished captures: replies to control requests and closes
    /// the window after the `--screenshot` capture. Returns `true` when the
    /// window should close.
    fn handle_captures(&mut self) -> bool {
        let mut close = false;
        for (path, result) in self.capture.take_done() {
            if self.options.screenshot.as_ref() == Some(&path) && self.screenshot_queued {
                if let Err(message) = &result {
                    *self.fatal.borrow_mut() = Some(UiError::Screenshot(message.clone()));
                }
                close = true;
                continue;
            }
            if let Some(index) = self
                .waiting
                .iter()
                .position(|p| p.screenshot_path() == Some(&path))
            {
                let pending = self.waiting.remove(index);
                match result {
                    Ok((path, width, height)) => pending.reply_screenshot(&path, width, height),
                    Err(message) => pending
                        .reply_error(&crate::CommandError::new(crate::ErrorKind::Io, message)),
                }
            }
        }
        close
    }

    // ---- frame -------------------------------------------------------------

    /// Whether this frame must close the window (exit deadline, frame limit,
    /// capture failure or a quit key).
    fn exit_requested(&mut self, ctx: &mut AppContext<'_>) -> bool {
        // Prompt 18 P1: a wall-clock exit for idle measurements; the frame
        // limit only works while frames are being drawn.
        if let Some(deadline) = self.exit_deadline {
            if Instant::now() >= deadline {
                ctx.request_exit();
                return true;
            }
            ctx.redraw_at(deadline);
        }
        if self.handle_captures() || self.frame_limit_reached() || self.quit {
            ctx.request_exit();
            return true;
        }
        false
    }

    /// Polls the font and asset workers; an outstanding job gets one short
    /// wake (the asset worker also wakes the loop itself).
    fn poll_workers(&mut self, ctx: &mut AppContext<'_>, now: Instant) {
        if self.poll_font_bakes(ctx) && !self.options.hidden_window {
            ctx.redraw_at(now + Duration::from_millis(25));
        }
        if self.poll_image_reloads() && !self.options.hidden_window {
            ctx.redraw_at(now + Duration::from_millis(25));
        }
        self.poll_assets();
    }

    fn run_update(&mut self, ctx: &mut AppContext<'_>) {
        if self.exit_requested(ctx) {
            return;
        }
        self.begin_frame_timing();
        // Playback, an opening audio device and the debounced write keep the
        // loop awake on their own; everything else sleeps.
        self.schedule_idle_work(ctx);
        self.clock = Duration::from_secs_f64(ctx.time.elapsed.max(0.0));
        let dpr = ctx.window.scale_factor() as f32;
        if (dpr - self.pixel_ratio).abs() > 1e-4 {
            ctx.render.set_2d_pixel_ratio(dpr);
            self.pixel_ratio = dpr;
        }
        if self.asset_generation == 0
            && self.start.is_none()
            && !self.options.hidden_window
            && self.editor.session().document().is_some()
        {
            // Prompt 17 S2: first-frame cost (asset scan/hash), measured.
            let _span = ferrous_engine::startup::span("motioner: refresh assets");
            self.refresh_assets();
        }
        if self.start.is_some() {
            self.update_start(ctx);
            if self.title_dirty {
                self.title_dirty = false;
                let title = self.last_title.clone();
                ctx.window.set_title(&title);
            }
            self.schedule_idle_work(ctx);
            return;
        }
        // Prompt 17 S2/S5: install worker results before this frame paints.
        let now = Instant::now();
        self.poll_workers(ctx, now);
        let layout = self.relayout(ctx);
        self.editor.view_mut().fit_zoom = canvas::fit_zoom(self.editor.session(), &layout);

        if self.menu_click(ctx, &layout) {
            self.pointer.pressed = None;
            self.schedule_idle_work(ctx);
            return;
        }
        self.handle_keys(ctx);
        // The background watcher wakes this frame on an external edit; the
        // session applies the debounce and ignores its own writes.
        if self.editor.session_mut().poll_changes(now) && self.editor.reload(self.clock) {
            self.reloaded();
        }
        self.start_initial_playback();
        let audio = if self.editor.transport().is_playing() {
            self.host().and_then(|host| {
                host.audio_position()
                    .map(|position| (position, host.audio_ended()))
            })
        } else {
            None
        };
        let transport = self.editor.transport_mut();
        let mut restart_audio = false;
        if transport.is_playing() {
            let before = transport.frame();
            if let Some((position, ended)) = audio {
                restart_audio = transport
                    .follow_audio(position, ended, self.clock)
                    .is_some();
            } else {
                transport.advance(self.clock);
            }
            let after = transport.frame();
            let duration = transport.duration();
            self.dropped = self
                .dropped
                .saturating_add(skipped_frames(before, after, duration));
        }
        if restart_audio {
            self.restart_audio();
        }
        self.poll_control();
        // A control command may request the close; exit on this frame so an
        // on-demand window does not wait for input that will never come.
        if self.quit {
            ctx.request_exit();
            return;
        }
        self.editor.sync_models();
        if self.title_dirty {
            self.title_dirty = false;
            let title = self.last_title.clone();
            ctx.window.set_title(&title);
        }
        self.tick_session();

        self.handle_pointer(ctx, &layout);
        self.poll_proxy_status();
        self.schedule_proxy_wake(ctx, now);
        {
            // Prompt 17 S2: starting device audio mixes the document's audio
            // on the first frame; measured so it does not hide elsewhere.
            let _span = ferrous_engine::startup::span("motioner: audio start");
            self.sync_audio();
        }
        // Prompt 17 S5: if the device finished opening after playback began,
        // join it at the frame currently on screen instead of jumping back.
        self.align_audio();
        self.reveal(&layout);
        self.editor.session_mut().flush_overrides(Instant::now());
        self.relayout(ctx);
        self.editor.sync_models();
        self.marquee = self.pointer.marquee_rect();
        self.retitle();
        self.schedule_idle_work(ctx);
    }

    /// Starts the initial playback once the first frame is visible.
    ///
    /// Prompt 17 S5: the audio device is opened on a worker; starting the
    /// transport immediately would either skip the first beat (aligning the
    /// late stream) or rewind the playhead. Waiting for the device keeps the
    /// first sample at frame 0. A device that never opens must not hold the
    /// transport forever, hence the 1.2 s cap.
    fn start_initial_playback(&mut self) {
        if !self.start_playing || self.frames_presented == 0 {
            return;
        }
        let has_audio = self.editor.session().document().is_some_and(|document| {
            document.nodes().any(|node| {
                matches!(
                    node.content(),
                    motioner_core::NodeContent::Audio(_) | motioner_core::NodeContent::Video(_)
                )
            })
        });
        let audio_ready = !has_audio || self.host().is_some_and(|host| host.audio_ready());
        let waited = self
            .start_play_wait
            .get_or_insert_with(Instant::now)
            .elapsed();
        if audio_ready || waited >= Duration::from_millis(1200) {
            self.start_playing = false;
            self.start_play_wait = None;
            self.run(&Command::Play);
        }
    }

    /// Aligns a device that finished opening after playback began.
    fn align_audio(&mut self) {
        if !self.audio_started || self.audio_aligned {
            return;
        }
        let Some(host) = self.host() else {
            return;
        };
        if host.audio_ready() {
            let _span = ferrous_engine::startup::span("motioner: audio align");
            host.audio_align(self.editor.frame());
            self.audio_aligned = true;
        }
    }

    /// Schedules the progress refresh while a proxy encodes, or the single
    /// wake that clears a completed indicator after its grace period.
    fn schedule_proxy_wake(&mut self, ctx: &mut AppContext<'_>, now: Instant) {
        if self.options.hidden_window {
            return;
        }
        if let Some(status) = &self.proxy_status {
            let delay = if status.ends_with("100%") {
                Duration::from_millis(3200)
            } else {
                Duration::from_millis(250)
            };
            ctx.redraw_at(now + delay);
        }
    }

    /// Refreshes the video memory readout and the proxy progress text.
    fn poll_proxy_status(&mut self) {
        if self.options.hidden_window {
            return;
        }
        let Some(host) = self.host.as_ref() else {
            return;
        };
        self.video_bytes = host.video_cache_bytes();
        let Some(document) = self.editor.session().document() else {
            self.proxy_status = None;
            return;
        };
        let path = self.editor.session().path();
        self.proxy_status = document.nodes().find_map(|node| {
            let motioner_core::NodeContent::Video(video) = node.content() else {
                return None;
            };
            host.proxy_progress(path, &video.source).map(|fraction| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
                format!("Proxy {percent}%")
            })
        });
    }

    /// Audio-layer identities muted by the editor: hidden layers, plus every
    /// non-soloed audio layer while any audio layer is soloed.
    fn audio_muted(&self) -> Vec<String> {
        let Some(document) = self.editor.session().document() else {
            return Vec::new();
        };
        let audio: Vec<_> = self
            .editor
            .outline()
            .iter()
            .filter(|row| {
                document.node(row.node).is_some_and(|node| {
                    matches!(
                        node.content(),
                        motioner_core::NodeContent::Audio(_) | motioner_core::NodeContent::Video(_)
                    )
                })
            })
            .map(|row| row.node)
            .collect();
        let solo = audio.iter().any(|node| self.editor.is_solo(*node));
        let mut muted = Vec::new();
        for node in audio {
            let visible = document
                .node(node)
                .is_some_and(motioner_core::Node::is_visible);
            if !visible || (solo && !self.editor.is_solo(node)) {
                muted.push(self.editor.node_identity(node));
            }
        }
        muted
    }

    /// Starts or stops device audio to match the transport.
    fn sync_audio(&mut self) {
        let playing = self.editor.transport().is_playing();
        if playing == self.audio_started {
            return;
        }
        let Some(host) = self.host() else {
            return;
        };
        if !playing {
            host.audio_stop();
            self.audio_started = false;
            self.audio_aligned = false;
            self.last_scrub_audio = None;
            return;
        }
        self.audio_started = true;
        let Some(document) = self.editor.session().document() else {
            return;
        };
        let muted = self.audio_muted();
        let path = self.editor.session().path().to_path_buf();
        let frame = self.editor.frame();
        let _ = host.audio_play(&path, document, frame, &muted);
        // The device may already be open (prewarmed): the alignment step in
        // `run_update` starts it at the current frame. A late open is aligned
        // when the worker reports it ready.
        self.audio_aligned = false;
    }

    /// Restarts device audio at the transport's loop start after a wrap.
    ///
    /// The host mixes a fresh range from the frame, so the first sample after
    /// the wrap is the first sample of the loop range (sample-exact), not the
    /// stale tail of the old stream.
    fn restart_audio(&mut self) {
        let Some(host) = self.host() else {
            return;
        };
        let Some(document) = self.editor.session().document() else {
            return;
        };
        let muted = self.audio_muted();
        let path = self.editor.session().path().to_path_buf();
        let frame = self.editor.frame();
        let _ = host.audio_play(&path, document, frame, &muted);
        self.audio_aligned = false;
    }

    /// Plays a short grain while scrubbing, at most every four frames.
    fn scrub_audio(&mut self) {
        if self.editor.transport().is_playing() {
            return;
        }
        let frame = self.editor.frame();
        if self
            .last_scrub_audio
            .is_some_and(|last| (last - frame).abs() < 4)
        {
            return;
        }
        let Some(host) = self.host() else {
            return;
        };
        let Some(document) = self.editor.session().document() else {
            return;
        };
        let muted = self.audio_muted();
        let path = self.editor.session().path().to_path_buf();
        host.audio_scrub(&path, document, frame, &muted);
        self.last_scrub_audio = Some(frame);
    }

    /// Whether `--exit-after-frames` closes the window now. With
    /// `--screenshot` the window closes after the capture instead.
    fn frame_limit_reached(&self) -> bool {
        self.options.screenshot.is_none()
            && self
                .options
                .exit_after_frames
                .is_some_and(|limit| self.frames_presented >= limit)
    }

    #[allow(clippy::too_many_lines)] // one arm per hit target
    fn tooltip(&self, layout: &Layout) -> Option<TooltipRequest> {
        if self.pointer.pressed.is_some() || self.pointer.hover_since.elapsed() < TOOLTIP_DELAY {
            return None;
        }
        let layer_scroll = self.scroll_px(PanelId::Layers);
        let (label, shortcut, anchor) = match self.pointer.hover? {
            Hit::Transport(button) => {
                let anchor = layout.transport.iter().find(|(b, _)| *b == button)?.1;
                let playing = self.editor.transport().is_playing();
                let (label, key) = match button {
                    TransportButton::ToStart => ("Go to start", "Home"),
                    TransportButton::StepBack => ("Previous frame", "Left"),
                    TransportButton::PlayPause if playing => ("Pause", "Space"),
                    TransportButton::PlayPause => ("Play", "Space"),
                    TransportButton::StepForward => ("Next frame", "Right"),
                    TransportButton::ToEnd => ("Go to end", "End"),
                    TransportButton::Loop => ("Loop playback", "L"),
                };
                (label, Some(key), anchor)
            }
            Hit::AssetRow(_) => (
                "Used by the layers shown in the \u{00d7}N column",
                None,
                Rect::default(),
            ),
            Hit::OrphanRebind(_) => (
                "Re-bind this override to the suggested layer",
                None,
                Rect::default(),
            ),
            Hit::LayerEye(i) => (
                "Toggle visibility",
                None,
                layout.layer_eye(layout.layer_row(i, layer_scroll)),
            ),
            Hit::LayerLock(i) => (
                "Toggle lock",
                None,
                layout.layer_lock(layout.layer_row(i, layer_scroll)),
            ),
            Hit::TimelineStopwatch(row) => (
                "Animate this property",
                None,
                self.timeline_row_widget(row, 0),
            ),
            Hit::TimelineKeyToggle(row) => (
                "Add or remove a key at the playhead",
                Some("K"),
                self.timeline_row_widget(row, 1),
            ),
            _ => return None,
        };
        Some(TooltipRequest {
            anchor,
            label: label.to_owned(),
            shortcut,
        })
    }

    fn timeline_row_widget(&self, row: usize, which: usize) -> Rect {
        self.timeline_layout
            .rows
            .iter()
            .find(|r| r.row == row)
            .and_then(|r| match which {
                0 => r.stopwatch,
                1 => r.key,
                _ => r.next,
            })
            .unwrap_or_default()
    }

    /// Bytes and counts per memory owner, for the P7 `memory-owners` line.
    ///
    /// Cross-lane helpers this calls: `PanelCache::byte_size()`/
    /// `PanelCache::batch_count()` (Lane A's `paint.rs`) and
    /// `RenderPlan::arena_bytes()` (`motioner_eval::plan`). The estimates are
    /// deliberately coarse for the document/plan items; the harness only needs
    /// to see which owner grows with the layer count.
    fn memory_owners(&self) -> MemoryOwners {
        let document = self.editor.session().document();
        let document_nodes = document.map_or(0, motioner_core::Document::len);
        let document_bytes_estimate = u64::try_from(document_nodes)
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::try_from(std::mem::size_of::<motioner_core::Node>()).unwrap_or(0));
        let plan = self.editor.session().plan();
        let plan_items = plan.items().len();
        MemoryOwners {
            document_nodes: u64::try_from(document_nodes).unwrap_or(u64::MAX),
            document_bytes_estimate,
            plan_items: u64::try_from(plan_items).unwrap_or(u64::MAX),
            plan_bytes_estimate: plan.arena_bytes(),
            panel_batches: u64::try_from(self.panel_cache.batch_count()).unwrap_or(u64::MAX),
            panel_bytes_estimate: u64::try_from(self.panel_cache.byte_size()).unwrap_or(u64::MAX),
            video_cache_bytes: u64::try_from(
                self.host().map_or(0, |host| host.video_cache_bytes()),
            )
            .unwrap_or(u64::MAX),
            image_cpu_bytes: self
                .painter
                .as_ref()
                .map_or(0, motioner_render::LivePainter::image_cpu_bytes),
            persistent_ui: self.persistent_ui,
            persistent_ui_frames: self.persistent_frames,
        }
    }

    fn frame_facts(&self, layout: &Layout) -> Rc<FrameFacts> {
        let view_state = self.editor.view();
        let key: FactsKey = (
            self.editor.session().generation(),
            self.editor.layer_flags_revision(),
            view_state.fit_zoom.to_bits(),
            view_state.zoom.unwrap_or(0.0).to_bits(),
            view_state.pan.0.to_bits(),
            view_state.pan.1.to_bits(),
            layout.canvas.x.to_bits(),
            layout.canvas.y.to_bits(),
            layout.canvas.w.to_bits(),
            layout.canvas.h.to_bits(),
        );
        if let Some((cached, facts)) = self.facts_cache.borrow().as_ref() {
            if *cached == key {
                return Rc::clone(facts);
            }
        }
        let view = canvas::viewport(self.editor.session(), self.editor.view(), layout);
        let comp_rect = view.map(|view| view.rect);
        let zoom = view.map_or(0.0, |view| view.scale);
        let suggestions = self.editor.orphan_suggestions_shared();
        let orphans: Vec<OrphanRow> = suggestions
            .iter()
            .map(|(entry, suggestions)| OrphanRow {
                id: entry.id.clone(),
                property: entry.property.clone(),
                suggestion: suggestions.first().cloned(),
            })
            .collect();
        let document = self.editor.session().document();
        let layer_states: Vec<(bool, bool)> = self
            .editor
            .outline()
            .iter()
            .map(|row| {
                let visible = document
                    .and_then(|document| document.node(row.node))
                    .is_some_and(motioner_core::Node::is_visible);
                (visible, self.editor.node_locked(row.node))
            })
            .collect();
        let layer_flags: Vec<(bool, bool)> = self
            .editor
            .outline()
            .iter()
            .map(|row| (self.editor.is_solo(row.node), self.editor.is_shy(row.node)))
            .collect();
        let facts = Rc::new(FrameFacts {
            comp_rect,
            zoom,
            orphans,
            layer_states,
            layer_flags,
        });
        *self.facts_cache.borrow_mut() = Some((key, Rc::clone(&facts)));
        facts
    }

    #[allow(clippy::too_many_lines)] // one immediate-mode paint pass
    fn run_draw_ui(&mut self, dc: &mut DrawContext<'_, '_>) {
        let ctx = &mut *dc.ctx;
        let layout = self.layout.unwrap_or_else(|| {
            let scale = self.scale(ctx);
            let model = self.shell_model(ctx, scale);
            crate::shell::headless_layout(
                ctx.window_size.0 as f32,
                ctx.window_size.1 as f32,
                scale,
                &model,
            )
        });
        let ui_fps = ctx.time.fps;
        self.frames_presented = self.frames_presented.saturating_add(1);
        if let Some(path) = self.options.screenshot.as_ref() {
            if !self.screenshot_queued
                && self.frames_presented >= self.options.exit_after_frames.unwrap_or(1)
            {
                self.screenshot_queued = true;
                self.capture.request(path.clone());
            }
        }
        if self.capture.poll(self.frames_presented) {
            ctx.request_screenshot();
        }
        if self.start.is_some() {
            self.draw_start(dc);
            return;
        }

        let frame = self.frame();
        if let Some(document) = self.editor.session().document() {
            let timeline = self.editor.timeline();
            write_visible_timeline_values(
                timeline,
                &self.timeline_layout.rows,
                document,
                frame,
                &mut self.timeline_values,
            );
        }
        if self.editor.session().document().is_some() {
            let transport = self.editor.transport();
            self.chrome.prepare(
                &layout,
                transport.duration(),
                transport.frame_rate(),
                frame,
                self.editor.selected_keys().len(),
            );
        } else {
            self.chrome.clear();
        }
        let canvas = {
            // Prompt 17 S2: composition paint (evaluate + paint), measured.
            let _span = ferrous_engine::startup::span("motioner: canvas");
            self.paint_canvas(ctx.render.renderer_mut(), &layout, frame)
        };
        // Prompt 18 P4: a proxy that outgrew its texture asked the worker for
        // the pixels again on this frame.
        self.start_image_reloads(ctx);
        if self.video_waiting && !self.options.hidden_window {
            // A decoded video frame is on its way; retry shortly instead of
            // holding the loop awake.
            ctx.redraw_at(Instant::now() + FRAME_BUDGET);
        }
        let file_name = self
            .editor
            .session()
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("untitled");
        self.file_name.clear();
        self.file_name.push_str(file_name);
        let facts = self.frame_facts(&layout);
        let tooltip = self.tooltip(&layout);
        let (mouse_x, mouse_y) = ctx.input.mouse_pos_f32();
        let override_rows = self.editor.override_rows();
        let code_panel = self.editor.code_panel();
        let editor = &self.editor;
        let transport = editor.transport();
        let mut view = View {
            layout: &layout,
            file_name: &self.file_name,
            document: editor.session().document(),
            outline: editor.outline(),
            layer_rows: editor.visible_outline(),
            selected: editor.selected_row(),
            hover: self.pointer.hover,
            pressed: self.pointer.pressed,
            frame,
            duration: transport.duration(),
            rate: transport.frame_rate(),
            playing: transport.is_playing(),
            looping: transport.looping(),
            diagnostics: editor.session().diagnostics(),
            comp_rect: facts.comp_rect,
            zoom: facts.zoom,
            selection_bounds: canvas.selection,
            selection_size: canvas.size,
            hover_bounds: canvas.hover,
            safe_area: editor.view().safe_area,
            guides: &self.guides,
            marquee: self.marquee,
            stats: Stats {
                ui_fps,
                eval_ms: self.eval_ms,
                dropped: self.dropped,
                allocations: 0,
                blur_ms: self.blur.last_ms(),
            },
            layer_scroll: self.scroll_px(PanelId::Layers),
            inspector_layout: &self.inspector_layout,
            timeline: editor.timeline(),
            timeline_values: &self.timeline_values,
            chrome: &self.chrome,
            timeline_layout: &self.timeline_layout,
            selected_keys: editor.selected_keys(),
            expanded: editor.expanded(),
            orphans: &facts.orphans,
            layer_states: &facts.layer_states,
            filter: editor.filter(),
            layer_flags: &facts.layer_flags,
            show_shy: editor.show_shy(),
            graph: editor.graph(),
            retime_delta: self.pointer.retime_delta(),
            override_rows: &override_rows,
            overrides_open: self.overrides_open,
            code_panel: &code_panel,
            code_open: self.code_open,
            bake_offer: self.bake_offer,
            left_tab: self.left_tab,
            assets: &self.assets,
            tooltip,
        };

        // Prompt 18 P6: a resize, a DPI change or a theme swap starts the
        // per-panel cache and the damage target over; every other frame reuses
        // the batch ranges of the panels whose content did not change.
        let cache_key: PanelCacheKey = (
            ctx.window_size.0,
            ctx.window_size.1,
            layout.metrics,
            self.theme.pasteboard,
            self.theme.accent,
        );
        if self.panel_cache_key != Some(cache_key) {
            self.panel_cache_key = Some(cache_key);
            self.panel_cache.invalidate_all();
            if let Some(target) = self.ui_target.as_mut() {
                target.invalidate_all();
            }
        }
        // T-GUI-0002 step 2: the shell's chrome (bars, panel surfaces and
        // dividers) goes first; the panels Motioner still paints go on top.
        if let Some(surface) = self.shell_ui.as_mut() {
            surface.draw_base(dc.gui, dc.font);
        }
        self.panel_cache.begin_frame();
        let mut p = Painter::cached(
            dc.gui,
            dc.font,
            &self.theme,
            layout.metrics,
            &mut self.panel_cache,
        );
        {
            // Prompt 17 S2: the chrome's first-frame layout and text, measured.
            let _span = ferrous_engine::startup::span("motioner: panels");
            panels::canvas::draw_overlays(&mut p, &view, self.started.elapsed().as_secs_f32());
            p.layer();
            // The counter covers exactly the outline (layers panel) and timeline
            // chrome, not the inspector, the composition paint or the GUI batch.
            let outline_before = crate::alloc::allocations();
            match self.left_tab {
                crate::LeftTab::Layers => panels::layers::draw(&mut p, &view),
                crate::LeftTab::Assets => panels::assets::draw(&mut p, &view),
            }
            let outline_after = crate::alloc::allocations();
            let timeline_before = crate::alloc::allocations();
            panels::timeline::draw(&mut p, &view);
            let timeline_after = crate::alloc::allocations();
            view.stats.allocations = outline_after
                .saturating_sub(outline_before)
                .saturating_add(timeline_after.saturating_sub(timeline_before));
            self.chrome_allocations.set(view.stats.allocations);
        }
        if self.file_drop_hover {
            draw_drop_hover(&mut p, &layout, mouse_x, mouse_y);
        }
        if view.bake_offer {
            p.layer();
            panels::overrides::draw_banner(&mut p, &view);
        }
        if view.code_open {
            p.layer();
            panels::code::draw(&mut p, &view);
        }
        if view.overrides_open {
            p.layer();
            panels::overrides::draw(&mut p, &view);
        }
        if let Some(request) = view.tooltip {
            p.layer();
            crate::widgets::tooltip(
                &mut p,
                request.anchor,
                layout.window,
                &request.label,
                request.shortcut,
            );
        }
        // Prompt 18 P6: report how much of the window this frame repainted and
        // keep the damage rectangles for an off-screen UI target. The engine
        // reads the fraction from the frame trace (lane F parses it); the
        // rectangles are held here until the engine exposes `PersistentUiTarget`
        // through `ferrous_gui` (see the hand-off), so partial present stays
        // off this phase.
        let damage = p.damage();
        let (width, height) = ctx.window_size;
        #[allow(clippy::cast_possible_truncation)]
        let fraction = damage.damaged_fraction(width as f32, height as f32) as f32;
        if width > 0 && height > 0 {
            ferrous_core::frame_trace::record_ui_damage(fraction);
        }
        // Prompt 18 P7 Fix 8: the same measured fraction decides whether the
        // engine's persistent offscreen target (when AppConfig opts in) may
        // copy only the damaged rects. Off unless the user opted in; the
        // engine wiring and the break-even live behind the flag.
        if self.persistent_ui && width > 0 && height > 0 {
            self.persistent_last = motioner_render::persistent_ui_within_break_even(
                fraction,
                motioner_render::PERSISTENT_UI_BREAK_EVEN,
            );
            if self.persistent_last {
                self.persistent_frames = self.persistent_frames.saturating_add(1);
            }
        } else {
            self.persistent_last = false;
        }
        let target = self.ui_target.get_or_insert_with(UiDamageTarget::default);
        target.record(&damage.rects, damage.full);
        // The shell's open menus go above every panel Motioner painted.
        if let Some(surface) = self.shell_ui.as_mut() {
            surface.draw_overlays(dc.gui, dc.font);
        }
    }
}

impl FerrousApp for PreviewApp {
    fn setup(&mut self, ctx: &mut AppContext<'_>) {
        crate::alloc::start();
        // Prompt 18 P1: keep the loop's wake handle for workers (control
        // endpoint, file watcher) and arm the wall-clock exit if requested.
        if !self.options.hidden_window {
            self.waker = Some(ctx.waker().clone());
            if let Some(control) = &self.control {
                control.install_waker(ctx.waker().clone());
            }
            if let Some(host) = self.host() {
                host.install_waker(ctx.waker().clone());
            }
            self.start_watch_worker();
        }
        if let Some(deadline) = self.exit_deadline {
            ctx.redraw_at(deadline);
        }
        let pasteboard = self.theme.pasteboard;
        ctx.render.enable_pure_2d(EngineColor::rgb(
            pasteboard[0],
            pasteboard[1],
            pasteboard[2],
        ));
        let painter = {
            // Prompt 17 S2: only the fallback face is registered here. The
            // faces a document's text uses are registered when the document
            // needs them (a worker pre-bakes them, `paint` registers any the
            // frame still misses), so the start screen pays for none of them.
            let fonts = self.fonts.clone().unwrap_or_default();
            LivePainter::lazy(ctx.render.renderer_mut(), fonts)
        };
        match painter {
            Ok(painter) => self.painter = Some(painter),
            Err(error) => {
                *self.fatal.borrow_mut() = Some(UiError::Painter(error));
                ctx.request_exit();
            }
        }
    }

    fn update(&mut self, ctx: &mut AppContext<'_>) {
        let _span = ferrous_engine::startup::span("motioner: update");
        self.run_update(ctx);
    }

    fn draw_ui(&mut self, dc: &mut DrawContext<'_, '_>) {
        let _span = ferrous_engine::startup::span("motioner: draw ui");
        self.run_draw_ui(dc);
    }

    fn on_window_event(
        &mut self,
        event: &ferrous_engine::winit::event::WindowEvent,
        ctx: &mut AppContext<'_>,
    ) {
        // Prompt 18 P6: timestamp every input that starts a frame, so the
        // engine reports input-to-present. A pointer move only starts one when
        // it changes what is drawn (its branches below record it); a wake
        // scheduled with `redraw_at` has no input and never counts as one.
        if is_immediate_redraw_input(event) {
            ferrous_core::frame_trace::record_input(Instant::now());
        }
        if self.start.is_some() {
            // T-GUI-0002: the start screen is a `GUIMaker` view; its surface
            // decides whether the event changes what is drawn (a pointer move
            // over nothing interactive asks for no frame).
            if let Some(surface) = self.start_ui.as_mut() {
                if surface.event(event) {
                    ferrous_core::frame_trace::record_input(Instant::now());
                    ctx.request_redraw();
                }
            } else {
                ctx.request_redraw();
            }
            return;
        }
        if matches!(
            event,
            ferrous_engine::winit::event::WindowEvent::Moved(_)
                | ferrous_engine::winit::event::WindowEvent::ScaleFactorChanged { .. }
        ) {
            // Another monitor may have another refresh rate.
            self.display_period_read = false;
        }
        let chrome_changed = self
            .shell_ui
            .as_mut()
            .is_some_and(|surface| surface.event(event));
        let ferrous_engine::winit::event::WindowEvent::CursorMoved { .. } = event else {
            if matches!(
                event,
                ferrous_engine::winit::event::WindowEvent::CursorLeft { .. }
            ) {
                // Prompt 18 P3: leaving the window clears the hover, but only
                // a hover that was set needs a frame.
                let changed = self.pointer.hover.take().is_some();
                if changed {
                    ferrous_core::frame_trace::record_input(Instant::now());
                    ctx.request_redraw();
                }
            }
            return;
        };
        let (mx, my) = ctx.input.mouse_pos_f32();
        let Some(layout) = self.layout else {
            // The first frame has not laid the editor out yet.
            ferrous_core::frame_trace::record_input(Instant::now());
            ctx.request_redraw();
            return;
        };
        if self.pointer.drag.is_some() || self.pointer.pressed.is_some() {
            // A gesture in progress (scrubbing the playhead, dragging a
            // number, a key or a splitter) follows every move, even when
            // neither the hover target nor the chrome changes.
            ferrous_core::frame_trace::record_input(Instant::now());
            ctx.request_redraw();
            return;
        }
        let hover = self.hover_at(&layout, mx, my);
        if hover != self.pointer.hover || chrome_changed {
            // The highlight, cursor or the hovered canvas node changed.
            ferrous_core::frame_trace::record_input(Instant::now());
            ctx.request_redraw();
        } else if hover == Some(Hit::Canvas) {
            // The canvas hover overlay follows the pointer even when the hit
            // kind is unchanged.
            ferrous_core::frame_trace::record_input(Instant::now());
            ctx.request_redraw();
        } else if self.tooltip(&layout).is_some() {
            // The target has a tooltip: schedule the one wake that shows it.
            let due = self.pointer.hover_since + TOOLTIP_DELAY;
            if Instant::now() < due {
                ctx.redraw_at(due);
            }
        }
    }

    fn on_screenshot(&mut self, screenshot: Screenshot) {
        self.capture.deliver(
            self.options.png_writer,
            screenshot.width,
            screenshot.height,
            &screenshot.rgba,
        );
    }

    fn on_file_drop(&mut self, event: FileDropEvent, ctx: &mut AppContext<'_>) {
        match event.kind {
            FileDropKind::Entered => {
                self.file_drop_hover = self.start.is_none();
            }
            FileDropKind::Left => self.file_drop_hover = false,
            FileDropKind::Dropped => {
                self.file_drop_hover = false;
                if self.start.is_some() || self.editor.session().document().is_none() {
                    return;
                }
                let (mx, my) = ctx.input.mouse_pos_f32();
                let target = self
                    .layout
                    .as_ref()
                    .and_then(|layout| drop::target_at(layout, mx, my));
                let point = target.filter(|target| target.places()).and_then(|_| {
                    let layout = self.layout?;
                    canvas::viewport(self.editor.session(), self.editor.view(), &layout)
                        .map(|viewport| viewport.to_composition(mx, my))
                });
                let path = event.path.to_string_lossy().into_owned();
                self.last_imported = None;
                self.run(&Command::ImportAsset { path });
                if let (Some(key), Some(point)) = (self.last_imported.clone(), point) {
                    self.run(&Command::PlaceAsset {
                        key,
                        frame: None,
                        x: Some(point.x),
                        y: Some(point.y),
                    });
                }
            }
        }
    }

    fn on_exit(&mut self) {
        // Prompt 17 S5: the window is already hidden when this runs. Force the
        // debounced overrides write, release the session lock and persist the
        // app state before the GPU teardown.
        let _span = ferrous_engine::startup::span("motioner: close save");
        let path = self.editor.session().path().to_path_buf();
        let has_project = self.start.is_none() && !path.as_os_str().is_empty();
        if has_project {
            let deadline = Instant::now() + Duration::from_secs(1);
            self.editor.session_mut().flush_overrides(deadline);
        }
        // Prompt 18 P7 Fix 6: one line per process with the bytes attributed
        // to each owner. The harness parses `memory-owners ` and compares the
        // 1,000- and 3,000-layer runs.
        if memory_report_enabled() {
            println!("memory-owners {}", self.memory_owners().to_json());
        }
        if let Some(host) = self.host() {
            host.audio_stop();
            if has_project {
                host.end_session(&path);
            }
            host.save_state();
        }
    }
}

/// Paints the drop highlight: the window always, plus the surface under the
/// pointer so the user knows whether the file will only be imported or also
/// placed on the canvas.
fn draw_drop_hover(p: &mut Painter<'_>, layout: &Layout, x: f32, y: f32) {
    let t = *p.theme;
    let mut accent = t.accent;
    accent[3] = 0.9;
    p.layer();
    p.stroke_rounded(
        layout.window.inset(p.m.px(2.0)),
        accent,
        p.m.px(4.0),
        p.m.px(2.0),
    );
    let Some(target) = drop::target_at(layout, x, y) else {
        return;
    };
    let surface = match target {
        drop::DropTarget::Assets => layout.layers.rect,
        drop::DropTarget::Canvas => layout.canvas,
        drop::DropTarget::Window => return,
    };
    p.stroke_rounded(surface.inset(p.m.px(2.0)), accent, p.m.px(4.0), p.m.px(2.0));
}

/// Values the editor draws from that only depend on the session, not on the
/// frame painting.
struct FrameFacts {
    comp_rect: Option<Rect>,
    zoom: f64,
    orphans: Vec<OrphanRow>,
    layer_states: Vec<(bool, bool)>,
    layer_flags: Vec<(bool, bool)>,
}

/// Writes value strings only for the timeline rows the current layout draws.
///
/// [`crate::timeline_model::TimelineRows::write_values`] formats every row of
/// the document, but a 3,000-layer list only shows the ~30 rows that intersect
/// the visible tracks. The layout already carries exactly those indices, so
/// this keeps the per-frame formatting work proportional to the visible rows
/// while writing into the same index positions the panel reads. Rows outside
/// the window are never read, so the pixels are identical.
fn write_visible_timeline_values(
    timeline: &crate::timeline_model::TimelineRows,
    visible: &[crate::timeline_model::RowRect],
    document: &motioner_core::Document,
    frame: Frame,
    out: &mut Vec<String>,
) {
    use crate::timeline_model::{write_content_text, write_value_text, RowKind};
    let Some(last) = visible.iter().map(|row| row.row).max() else {
        return;
    };
    if out.len() <= last {
        out.resize_with(last + 1, String::new);
    }
    for row_rect in visible {
        let Some(row) = timeline.rows().get(row_rect.row) else {
            continue;
        };
        let text = &mut out[row_rect.row];
        text.clear();
        match row.kind {
            RowKind::Layer { .. } => {}
            RowKind::Transform { property, axis, .. } => {
                write_value_text(text, document, row.node, property, axis, frame);
            }
            RowKind::Content { field, .. } => {
                write_content_text(text, document, row.node, field, frame);
            }
        }
    }
}

/// Modifier state for this frame.
fn modifiers(ctx: &AppContext<'_>) -> Modifiers {
    Modifiers {
        shift: ctx.input.is_key_down(KeyCode::ShiftLeft)
            || ctx.input.is_key_down(KeyCode::ShiftRight),
        ctrl: ctx.input.is_key_down(KeyCode::ControlLeft)
            || ctx.input.is_key_down(KeyCode::ControlRight),
        alt: ctx.input.is_key_down(KeyCode::AltLeft) || ctx.input.is_key_down(KeyCode::AltRight),
    }
}

/// The refresh period of the window's monitor, when the platform reports one
/// within a sane range (24 to 1000 Hz).
fn display_period(ctx: &AppContext<'_>) -> Option<Duration> {
    let millihertz = ctx.window.current_monitor()?.refresh_rate_millihertz()?;
    (24_000..=1_000_000)
        .contains(&millihertz)
        .then(|| Duration::from_secs_f64(1000.0 / f64::from(millihertz)))
}

/// One frame period at `rate`, or the 60 fps budget for a degenerate rate.
fn playback_period(rate: FrameRate) -> Duration {
    let fps = rate.as_f64();
    if fps.is_finite() && fps > 0.5 {
        Duration::from_secs_f64(1.0 / fps)
    } else {
        FRAME_BUDGET
    }
}

/// Whether a window event starts a frame without a hit test deciding it.
///
/// Presses, the wheel, keys, a resize and a scale change make the on-demand
/// loop draw on their own. A pointer move is opt-out (prompt 18 P3), so its
/// branches record the input only when they actually request a redraw and a
/// move over a static area stays free.
fn is_immediate_redraw_input(event: &ferrous_engine::winit::event::WindowEvent) -> bool {
    use ferrous_engine::winit::event::WindowEvent;
    matches!(
        event,
        WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Duration;

    use super::{playback_period, PreviewApp, PreviewOptions, FRAME_BUDGET};
    use crate::command::Command;
    use crate::editor::Editor;
    use crate::layout::{Layout, PanelSizes};
    use motioner_core::FrameRate;

    const HELLO: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/hello.motion"
    ));

    /// A private folder for one test's copy of the example program.
    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An editor on a private copy of `examples/hello.motion`.
    fn hello_editor(name: &str) -> Result<(Editor, TempDir), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("motioner_app_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("hello.motion");
        std::fs::write(&path, HELLO)?;
        Ok((Editor::open(&path)?, TempDir(dir)))
    }

    fn preview(editor: Editor) -> PreviewApp {
        PreviewApp::new(
            editor,
            PreviewOptions::default(),
            None,
            Rc::new(RefCell::new(None)),
            "frame facts".to_owned(),
        )
    }

    #[test]
    fn frame_facts_cache_covers_every_input() -> Result<(), Box<dyn std::error::Error>> {
        let (editor, _dir) = hello_editor("facts")?;
        let mut app = preview(editor);
        let layout = Layout::for_window(1600.0, 900.0, 1.0, PanelSizes::default());
        let facts = app.frame_facts(&layout);
        assert!(
            Rc::ptr_eq(&facts, &app.frame_facts(&layout)),
            "unchanged inputs must reuse the cache"
        );

        let generation = app.editor.session().generation();
        app.editor.reload(Duration::ZERO);
        assert!(app.editor.session().generation() > generation);
        let after = app.frame_facts(&layout);
        assert!(
            !Rc::ptr_eq(&facts, &after),
            "a new session generation must refresh the facts"
        );
        let facts = after;

        app.editor.view_mut().zoom = Some(2.0);
        let after = app.frame_facts(&layout);
        assert!(
            !Rc::ptr_eq(&facts, &after),
            "a view-geometry change must refresh the facts"
        );
        let facts = after;

        let id = app.editor.outline()[0].identity.clone();
        app.run(&Command::Solo {
            id: id.clone(),
            on: true,
        });
        let after = app.frame_facts(&layout);
        assert!(
            !Rc::ptr_eq(&facts, &after),
            "toggling solo must refresh the facts"
        );
        let facts = after;

        app.run(&Command::Shy { id, on: true });
        let after = app.frame_facts(&layout);
        assert!(
            !Rc::ptr_eq(&facts, &after),
            "toggling shy must refresh the facts"
        );
        Ok(())
    }

    #[test]
    fn shell_messages_open_close_and_apply() -> Result<(), Box<dyn std::error::Error>> {
        use crate::shell::{OpenMenu, ShellMsg};
        let (editor, _dir) = hello_editor("shell")?;
        let mut app = preview(editor);
        let open = |app: &PreviewApp| match (app.menu_open, app.view_menu_open) {
            (true, false) => OpenMenu::File,
            (false, true) => OpenMenu::View,
            (false, false) => OpenMenu::None,
            (true, true) => panic!("two menus open at once"),
        };

        app.on_shell(ShellMsg::ToggleFileMenu);
        assert_eq!(open(&app), OpenMenu::File);
        app.on_shell(ShellMsg::ToggleViewMenu);
        assert_eq!(open(&app), OpenMenu::View, "View replaces File");
        app.on_shell(ShellMsg::ToggleViewMenu);
        assert_eq!(open(&app), OpenMenu::None, "a second click closes");

        app.on_shell(ShellMsg::ToggleViewMenu);
        app.on_shell(ShellMsg::View(crate::layout::ViewAction::Code));
        assert_eq!(open(&app), OpenMenu::None, "an item closes its menu");
        assert!(app.code_open, "and dispatches");

        let snap = app.editor.view().snap;
        app.on_shell(ShellMsg::Snap);
        assert_eq!(app.editor.view().snap, !snap);
        let safe = app.editor.view().safe_area;
        app.on_shell(ShellMsg::SafeArea);
        assert_eq!(app.editor.view().safe_area, !safe);
        app.editor.view_mut().zoom = Some(3.0);
        app.on_shell(ShellMsg::ZoomFit);
        assert_eq!(
            app.editor.view().zoom,
            None,
            "zoom fit drops the manual zoom"
        );
        Ok(())
    }

    #[test]
    fn playback_period_follows_the_composition_rate() {
        assert_eq!(
            playback_period(FrameRate::new(60, 1).unwrap()),
            Duration::from_nanos(16_666_667)
        );
        // A degenerate rate falls back to the 60 fps budget.
        assert_eq!(
            playback_period(FrameRate::new(1, 4000).unwrap()),
            FRAME_BUDGET
        );
    }

    #[test]
    fn the_memory_owners_line_lists_every_owner() {
        let report = super::MemoryOwners {
            document_nodes: 3000,
            document_bytes_estimate: 600_000,
            plan_items: 3000,
            plan_bytes_estimate: 1_000_000,
            panel_batches: 40,
            panel_bytes_estimate: 20_000,
            video_cache_bytes: 0,
            image_cpu_bytes: 0,
            persistent_ui: false,
            persistent_ui_frames: 0,
        };
        let json = report.to_json();
        for key in [
            "document_nodes",
            "document_bytes_estimate",
            "plan_items",
            "plan_bytes_estimate",
            "panel_batches",
            "panel_bytes_estimate",
            "video_cache_bytes",
            "image_cpu_bytes",
        ] {
            assert!(json.contains(key), "{key} missing");
        }
        assert!(json.contains("\"persistent_ui\":false"));
        assert!(json.starts_with('{') && json.ends_with('}'));
    }
}
