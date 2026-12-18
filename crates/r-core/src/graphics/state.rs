//! The par() state machine exactly as GNU's par.c semantics pin it —
//! dumb override storage for most parameters, the layout cascade for
//! the region-coupled ones, and the new/page/pending-mfg interactions
//! the oracle fixtures byte-pin.

use super::layout::{LayoutResult, LayoutState, ParValue, Regions};
use crate::heap::Heap;
use r_graphics_engine::afm::PostScriptFamily;
use r_graphics_engine::ps::{PostScriptColorModel, PostScriptPaper};
use r_graphics_engine::{Color, DrawOperation, Scene};
use std::collections::BTreeMap;
use std::rc::Rc;

/// GNU's default logical values — the small set the fixtures read.
fn default_logical(name: &str) -> Option<bool> {
    match name {
        "xlog" | "ylog" | "ask" | "new" | "xpd" => Some(false),
        "ann" => Some(true),
        _ => None,
    }
}

/// GNU's GInit/GReset defaults for the parameters stored verbatim, typed
/// exactly as par.c's Query renders them. Region-coupled parameters are
/// answered by the layout cascade before this table is consulted.
fn gnu_default(name: &str) -> Option<ParValue> {
    let real = |v: f64| Some(ParValue::Real(vec![v]));
    let int = |v: i32| Some(ParValue::Integer(vec![v]));
    let text = |v: &str| Some(ParValue::String(v.to_owned()));
    match name {
        "adj" => real(0.5),
        "cex.axis" | "cex.lab" | "cex.sub" | "lheight" | "lwd" | "smo" => real(1.0),
        "cex.main" => real(1.2),
        "crt" | "srt" => real(0.0),
        "lmitre" => real(10.0),
        "mkh" => real(0.001),
        "tck" => Some(ParValue::Real(vec![f64::from_bits(
            crate::object::NA_REAL_BITS,
        )])),
        "tcl" => real(-0.5),
        "ylbias" => real(0.2),
        "mgp" => Some(ParValue::Real(vec![3.0, 1.0, 0.0])),
        "usr" => Some(ParValue::Real(vec![0.0, 1.0, 0.0, 1.0])),
        "err" | "las" => int(0),
        "font" | "font.axis" | "font.lab" | "font.sub" | "pch" => int(1),
        "font.main" => int(2),
        "lab" => Some(ParValue::Integer(vec![5, 5, 7])),
        "bty" => text("o"),
        "col" | "col.axis" | "col.lab" | "col.main" | "col.sub" | "fg" => text("black"),
        "family" => text(""),
        "lend" | "ljoin" => text("round"),
        "lty" => text("solid"),
        "xaxs" | "yaxs" => text("r"),
        "xaxt" | "yaxt" => text("s"),
        _ => default_logical(name).map(|v| ParValue::Logical(vec![i32::from(v)])),
    }
}

/// The whole par/device state a session carries — one device per
/// session exactly as the portable contract's single render target.
#[derive(Debug)]
pub struct GraphicsParState {
    /// The color palette exactly as GNU's per-device state — palette()
    /// reads and replaces it, empty falling back to the R 4.x default.
    pub palette: Vec<String>,
    pub layout: LayoutState,
    overrides: BTreeMap<String, ParValue>,
    /// GNU keeps `par(mfg=)`'s implicit `new=TRUE` on an unused device
    /// until the first GNewPlot consumes it.
    pending_mfg_before_first_plot: bool,
    /// Whether any plot frame has begun on this device — GNU's
    /// plot.new-called device flag.
    frame_started: bool,
    /// The device's raster geometry at 72dpi — owner-installed.
    device_width: f64,
    device_height: f64,
    /// The frame's owned display list — the pure world's rendering
    /// output exactly as GNU's device bitmap, backend-neutral so
    /// embedders replay onto any target.
    scene: Scene,
    file_pages: Vec<Scene>,
    page_payload: usize,
    recording_start: Option<usize>,
    pub grid: GridState,
    /// File-backed device target exactly as GNU's one-active-device
    /// model — svg()/png() set it, dev.off() flushes and clears.
    pub device_file: Option<String>,
    /// The open device's serialization format — vector text or raster
    /// pixels exactly as GNU's device types distinguish.
    pub device_kind: DeviceKind,
    /// Pages begun on this device — the clear events the reset display
    /// list itself can no longer distinguish.
    page_count: u32,
    /// GNU's numbered device table exactly as devices.c arranges it: the
    /// slot index is the R-level device number minus one, so slot 0 is
    /// device 1 — the null device, permanently open. The current device's
    /// whole context is the active state itself; open-but-idle devices
    /// bank their whole context in their slot, so plots drawn into one
    /// device can never leak into another's pending output.
    device_slots: Vec<DeviceSlot>,
    /// GNU's R_CurrentDevice as an R-level device number — 1 is the null
    /// device.
    current_device: usize,
    /// Host-render boundary state. While an embedder-owned surface is
    /// evaluating, a file device opened by R code banks the host surface
    /// here so the two devices cannot overwrite each other's geometry or
    /// pending output.
    host_boundary: Option<HostBoundaryState>,
}

/// One entry in the numbered device table.
#[derive(Debug)]
enum DeviceSlot {
    /// No device open at this number — GNU's empty .Devices entry.
    Free,
    /// The device at this number is open and current: its whole context
    /// is the active state itself rather than anything banked here.
    Current,
    /// The device at this number is open but not current — the whole
    /// context banks here exactly as GNU keeps it on the device itself.
    Banked(Box<DeviceStateSnapshot>),
}

/// The file-backed device's output format exactly as GNU's device
/// types: vector text for svg(), raster pixels for png().
#[derive(Debug, Clone, PartialEq)]
pub enum DeviceKind {
    Svg,
    Png,
    /// Raster size when the recording uses a different logical DPI.
    PngRaster {
        width: u32,
        height: u32,
    },
    Pdf {
        colormodel: r_graphics_engine::PdfColorModel,
        family: String,
        use_kerning: bool,
        compress: bool,
        discard: bool,
        /// `onefile = FALSE` writes each page to its own %d-expanded file.
        onefile: bool,
    },
    PostScript {
        family: PostScriptFamily,
        /// Keep the declared spellings: aliases can share metrics without
        /// admitting one another on a PostScript device.
        family_names: Vec<String>,
        /// Additional device-admitted Type 1 families in constructor order.
        fonts: Vec<PostScriptFamily>,
        horizontal: bool,
        onefile: bool,
        paper: PostScriptPaper,
        pagecentre: bool,
        colormodel: PostScriptColorModel,
        use_kerning: bool,
        fill_odd_even: bool,
        /// Unrotated paper dimensions in points, as used by DocumentMedia
        /// and the landscape page-begin translation.
        paper_width: f32,
        paper_height: f32,
        /// Exact rotated-device drawing dimensions in points.
        device_width: f32,
        device_height: f32,
        /// DSC bounding box after GNU's landscape ordering rule.
        bounding_box: [f32; 4],
        /// Device-coordinate origin offsets in points before rotation.
        x_offset: f32,
        y_offset: f32,
        max_point_size: i32,
        /// Constructor background.  Alpha zero encodes GNU's transparent bg.
        bg: Color,
        /// Constructor foreground and documented title.
        fg: Color,
        title: String,
    },
}

#[derive(Debug, Clone)]
pub struct GridViewport {
    /// Counterclockwise degrees including all ancestor viewports.
    pub rotation: f64,
    /// Effective clip rectangle in scene coordinates, including inheritance.
    pub clip: Option<[f32; 4]>,
    /// Re-entering this viewport must repeat the unsupported rotation warning.
    pub clip_rejected: bool,
    pub fontsize: f64,
    pub cex: f64,
    pub left: f64,
    pub bottom: f64,
    pub width: f64,
    pub height: f64,
    pub columns: Vec<f64>,
    pub rows: Vec<f64>,
}

/// The grid display list is local to a device page. Encoded graphs also
/// survive a suspended host boundary where no heap roots can be traced.
#[derive(Debug)]
pub struct GridCommand {
    pub kind: String,
    pub bytes: Vec<u8>,
    name: Option<String>,
    _charge: crate::heap::WorkspaceCharge,
}

impl GridCommand {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

#[derive(Debug, Clone, Default)]
pub struct GridState {
    pub viewports: BTreeMap<Vec<String>, GridViewport>,
    pub path: Vec<String>,
    pub next_viewport: usize,
    pub viewport_bytes: usize,
    records: Vec<Rc<GridCommand>>,
    replay_start: usize,
    pub drawing_operations: usize,
}

impl GridState {
    /// GNU grid's display list remains searchable even when the separate
    /// graphics-engine display list used for replayPlot() is inhibited.
    pub fn recorded_commands(&self) -> &[Rc<GridCommand>] {
        &self.records[self.replay_start..]
    }

    pub fn all_records(&self) -> &[Rc<GridCommand>] {
        &self.records
    }

    pub fn named_grob(&self, name: &str) -> Option<Rc<GridCommand>> {
        self.records
            .iter()
            .find(|entry| entry.name.as_deref() == Some(name))
            .cloned()
    }

    pub fn record(
        heap: &mut Heap,
        kind: String,
        name: Option<String>,
        bytes: Vec<u8>,
    ) -> Result<(), crate::eval::EvalError> {
        let recording = heap.graphics.display_list_recording();
        if !recording && name.is_none() {
            return Ok(());
        }
        // Charge each shared allocation once until its last snapshot is
        // dropped. Include the Rc header and the small-vector growth floor.
        let retained = size_of::<GridCommand>()
            .saturating_add(2 * size_of::<usize>() + 4 * size_of::<Rc<GridCommand>>())
            .saturating_add(kind.capacity())
            .saturating_add(name.as_ref().map_or(0, String::capacity))
            .saturating_add(bytes.capacity());
        heap.check_allocation(
            retained.saturating_add(heap.graphics.grid.viewport_bytes),
            1,
        )?;
        let charge = heap.reserve_workspace(retained)?;
        let grid = &mut heap.graphics.grid;
        grid.records
            .try_reserve(1)
            .map_err(|_| crate::eval::EvalError::TypeError("allocation is too large"))?;
        grid.records.push(Rc::new(GridCommand {
            kind,
            name,
            bytes,
            _charge: charge,
        }));
        if !recording {
            grid.replay_start = grid.records.len();
        }
        Ok(())
    }

    fn inhibit_replay(&mut self) {
        self.records.retain(|record| record.name.is_some());
        self.records.shrink_to_fit();
        self.replay_start = self.records.len();
        self.drawing_operations = 0;
    }
}

/// Every device-local piece of `GraphicsParState`. Host rendering and file
/// devices are separate devices in GNU even though this portable runtime
/// exposes one active device slot at a time; boundary handoffs therefore
/// move the whole context, never just the pixel dimensions.
#[derive(Debug, Clone)]
struct DeviceStateSnapshot {
    layout: LayoutState,
    overrides: BTreeMap<String, ParValue>,
    pending_mfg_before_first_plot: bool,
    frame_started: bool,
    device_width: f64,
    device_height: f64,
    scene: Scene,
    file_pages: Vec<Scene>,
    page_payload: usize,
    recording_start: Option<usize>,
    grid: GridState,
    device_file: Option<String>,
    device_kind: DeviceKind,
    page_count: u32,
}

/// A file device suspended while an embedder-owned host surface evaluates.
/// The scene, geometry, layout cascade, page counter and plot-in-progress
/// flags are all preserved: flushing or restoring the device must behave
/// as though the host surface never touched it.
#[derive(Debug)]
pub struct SuspendedFileDevice {
    null_slot: DeviceSlot,
    number: usize,
    state: DeviceStateSnapshot,
}

impl SuspendedFileDevice {
    /// The output path passed to the file-device primitive.
    pub fn file(&self) -> &str {
        self.state
            .device_file
            .as_deref()
            .expect("suspended file device always carries its output path")
    }

    /// The serialization format selected by the device primitive.
    pub fn kind(&self) -> DeviceKind {
        self.state.device_kind.clone()
    }

    /// The pending page exactly as recorded at the device's own geometry.
    pub fn scene(&self) -> &Scene {
        &self.state.scene
    }

    pub fn file_pages(&self) -> &[Scene] {
        &self.state.file_pages
    }
}

/// Token for one host-surface boundary. It is intentionally not `Copy`:
/// reconciliation must consume the token exactly once, after evaluation and
/// after the host has read or rasterized its own scene.
#[derive(Debug)]
pub struct HostDeviceSuspension {
    existing_surface: bool,
    file_device: Option<SuspendedFileDevice>,
}

impl HostDeviceSuspension {
    /// The file device displaced by the host surface, when one was open.
    pub fn file_device(&self) -> Option<&SuspendedFileDevice> {
        self.file_device.as_ref()
    }
}

/// A capture is a numbered device for one host evaluation. Keep its
/// finished scene if R closes it while a different device remains open.
#[derive(Debug, Default)]
struct HostBoundaryState {
    suspended_bytes: usize,
    number: Option<usize>,
    closed: Option<(u32, Scene)>,
}

/// Detach the current output for host suspension or session teardown.
pub fn take_file_device(heap: &mut Heap) -> Option<SuspendedFileDevice> {
    let graphics = &mut heap.graphics;
    graphics.device_file.as_ref()?;
    let state = graphics.take_device_state();
    graphics.device_file = None;
    Some(SuspendedFileDevice {
        null_slot: std::mem::replace(&mut graphics.device_slots[0], DeviceSlot::Free),
        number: graphics.current_device,
        state,
    })
}

/// Suspend the active file device before crossing into embedder-owned host
/// rendering. The device is hidden for the duration of that host surface:
/// drawing in the render evaluation cannot append to its pending page, and
/// host resizing cannot rewrite its geometry. Reconciliation consumes the
/// returned token and either restores the device or reports it as superseded.
pub fn suspend_file_device(heap: &mut Heap) -> HostDeviceSuspension {
    let existing_surface = heap.graphics.current_device != 1 && heap.graphics.device_file.is_none();
    let file_device = take_file_device(heap);
    let graphics = &mut heap.graphics;
    // A suspended file lends its slot to the capture. Otherwise take
    // a free slot just as a newly opened file device would.
    if graphics.current_device == 1 {
        graphics.device_slots[0] = DeviceSlot::Free;
        graphics.activate_free_slot();
    }
    graphics.host_boundary = Some(HostBoundaryState {
        suspended_bytes: file_device.as_ref().map_or(0, |file| {
            file.state.scene_bytes() + file.null_slot.scene_bytes()
        }),
        number: Some(graphics.current_device),
        closed: None,
    });
    HostDeviceSuspension {
        file_device,
        existing_surface,
    }
}

/// Restore the device ownership arrangement after host rendering. A file
/// device opened by the render evaluation is newer than the suspended one
/// and keeps the runtime's single active-device slot; in that case the
/// suspended device is returned so the host can close it by flushing its
/// untouched pending output at its own geometry. Otherwise the suspended
/// device is restored exactly as it was, and the return value is `None`.
pub fn reconcile_file_device(
    heap: &mut Heap,
    suspension: HostDeviceSuspension,
) -> Option<SuspendedFileDevice> {
    let graphics = &mut heap.graphics;
    if let Some(number) = graphics.host_boundary.take().and_then(|b| b.number) {
        // A surface already open before capture remains an ordinary device.
        if suspension.existing_surface {
            return None;
        }
        let slot = std::mem::replace(&mut graphics.device_slots[number - 1], DeviceSlot::Free);
        if number == graphics.current_device {
            graphics.current_device = 1;
            graphics.device_slots[0] = DeviceSlot::Current;
        } else if graphics.device_file.is_some() && suspension.file_device.is_none() {
            // A newly opened file outlives the boundary. Return its
            // displaced canvas to the null slot for the later close.
            graphics.device_slots[0] = slot;
        }
    }
    let mut file_device = suspension.file_device?;
    if graphics.device_file.is_some() || graphics.device_number_open(file_device.number) {
        std::mem::swap(&mut graphics.device_slots[0], &mut file_device.null_slot);
        Some(file_device)
    } else {
        graphics.current_device = file_device.number;
        graphics.device_slots[0] = file_device.null_slot;
        graphics.device_slots[file_device.number - 1] = DeviceSlot::Current;
        graphics.restore_device_state(file_device.state);
        None
    }
}

/// The validated figure transition exactly as the old world's
/// prepare/commit split — a failed region check consumes nothing.
pub struct PlotFigureTransition {
    layout: Option<LayoutState>,
    pending_mfg_before_first_plot: bool,
}

const SCENE_BYTE_LIMIT: usize = 16 * 1024 * 1024;

fn take_scene(scene: &mut Scene) -> Scene {
    let (width, height) = scene.dimensions();
    std::mem::replace(
        scene,
        Scene::with_byte_limit(width, height, SCENE_BYTE_LIMIT),
    )
}

impl DeviceSlot {
    fn scene_bytes(&self) -> usize {
        match self {
            Self::Banked(state) => state.scene_bytes(),
            _ => 0,
        }
    }
}

impl DeviceStateSnapshot {
    fn scene_bytes(&self) -> usize {
        self.scene.retained_bytes()
            + self.page_payload
            + self.file_pages.capacity() * size_of::<Scene>()
    }
}

impl GraphicsParState {
    /// Include all open devices and the file device lent to a host capture.
    /// Completed pages are cached so heap admission never walks their drawings.
    pub fn scene_bytes(&self) -> usize {
        let active = self.scene.retained_bytes()
            + self.page_payload
            + self.file_pages.capacity() * size_of::<Scene>();
        let boundary = self.host_boundary.as_ref().map_or(0, |b| {
            b.suspended_bytes + b.closed.as_ref().map_or(0, |(_, s)| s.retained_bytes())
        });
        active
            + boundary
            + self
                .device_slots
                .iter()
                .map(DeviceSlot::scene_bytes)
                .sum::<usize>()
    }
}

impl Default for GraphicsParState {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphicsParState {
    pub fn new() -> Self {
        Self {
            layout: LayoutState::default(),
            overrides: BTreeMap::new(),
            pending_mfg_before_first_plot: false,
            frame_started: false,
            device_width: 504.0,
            device_height: 504.0,
            scene: Scene::with_byte_limit(504, 504, SCENE_BYTE_LIMIT),
            file_pages: Vec::new(),
            page_payload: 0,
            recording_start: Some(0),
            grid: GridState::default(),
            device_file: None,
            device_kind: DeviceKind::Svg,
            page_count: 0,
            palette: Vec::new(),
            device_slots: vec![DeviceSlot::Current],
            current_device: 1,
            host_boundary: None,
        }
    }

    /// Read the frame's display list — embedders replay or diff it.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Mutable scene access for primitive emission exactly as GNU's
    /// device holds the frame under construction.
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    /// Never expose a truncated page, even through a caught drawing error.
    pub fn discard_overflowed_page(&mut self) -> bool {
        if !self.scene.overflowed() {
            return false;
        }
        self.scene.reset();
        self.recording_start = self.recording_start.map(|_| 0);
        self.grid = GridState::default();
        self.frame_started = false;
        true
    }

    /// A file or host capture can receive graphics during this evaluation.
    pub fn has_active_device(&self) -> bool {
        self.current_device != 1
    }

    /// A standalone surface uses GNU's default upward y axis. The file
    /// SVG and explicit host capture use downward screen coordinates.
    pub fn uses_screen_coordinates(&self) -> bool {
        self.has_active_device() && (self.device_file.is_some() || self.host_boundary.is_some())
    }

    /// Raster and screen coordinates measure y down from the top edge.
    pub fn device_y_down(&self) -> bool {
        matches!(
            self.device_kind,
            DeviceKind::Png | DeviceKind::PngRaster { .. }
        ) || (matches!(self.device_kind, DeviceKind::Svg) && self.uses_screen_coordinates())
    }

    pub fn file_pages(&self) -> &[Scene] {
        &self.file_pages
    }

    pub fn set_display_list_recording(&mut self, enabled: bool) {
        if enabled {
            if self.recording_start.is_none() {
                self.recording_start = Some(self.scene.operations().len());
                self.grid.drawing_operations = 0;
            }
        } else {
            self.recording_start = None;
            self.grid.inhibit_replay();
        }
    }

    pub fn display_list_recording(&self) -> bool {
        self.recording_start.is_some()
    }

    pub fn recorded_operations(&self) -> &[DrawOperation] {
        self.recording_start
            .and_then(|index| self.scene.operations().get(index..))
            .unwrap_or_default()
    }

    /// Begin a fresh page exactly as GNU's device clear: the display
    /// list resets with the background clear as its first operation.
    pub fn clear_scene(&mut self) {
        self.clear_scene_with_background(Color::WHITE);
    }

    pub fn clear_scene_with_background(&mut self, background: Color) {
        // Every file device banks its finished pages: multi-page PNG/SVG
        // output writes one %d-expanded file per page exactly as GNU.
        if !matches!(self.device_kind, DeviceKind::Pdf { discard: true, .. })
            && self.device_file.is_some()
            && !self.scene.operations().is_empty()
        {
            let (width, height) = self.scene.dimensions();
            // Banked pages remain resident until file device close. Charge
            // their storage to the same device, without rescanning old pages.
            let remaining = self
                .scene
                .remaining_bytes()
                .saturating_sub(size_of::<Scene>());
            self.page_payload += self.scene.retained_bytes();
            self.file_pages.push(std::mem::replace(
                &mut self.scene,
                Scene::with_byte_limit(width, height, remaining),
            ));
        } else {
            self.scene.reset();
        }
        self.recording_start = self.recording_start.map(|_| 0);
        self.grid = GridState::default();
        self.scene.push(DrawOperation::Clear(background));
        self.page_count += 1;
    }

    /// How many pages this device has begun — embedders diffing the
    /// scene across evals use the counter to detect page turns.
    pub fn page_count(&self) -> u32 {
        self.page_count
    }

    /// Capture the complete device-local context. The host-boundary
    /// bookkeeping is deliberately excluded: it describes a temporary
    /// ownership handoff, not the device being captured.
    fn take_device_state(&mut self) -> DeviceStateSnapshot {
        DeviceStateSnapshot {
            layout: self.layout.clone(),
            overrides: self.overrides.clone(),
            pending_mfg_before_first_plot: self.pending_mfg_before_first_plot,
            frame_started: self.frame_started,
            device_width: self.device_width,
            device_height: self.device_height,
            scene: take_scene(&mut self.scene),
            file_pages: std::mem::take(&mut self.file_pages),
            page_payload: std::mem::take(&mut self.page_payload),
            recording_start: self.recording_start,
            grid: self.grid.clone(),
            device_file: self.device_file.clone(),
            device_kind: self.device_kind.clone(),
            page_count: self.page_count,
        }
    }

    /// Restore a complete device-local context without recalculating it.
    /// Recomputing the layout at the nominal size would lose figure state
    /// (`mfg`, current cell, plot-in-progress and region transforms) that
    /// GNU preserves on the device itself.
    fn restore_device_state(&mut self, state: DeviceStateSnapshot) {
        self.layout = state.layout;
        self.overrides = state.overrides;
        self.pending_mfg_before_first_plot = state.pending_mfg_before_first_plot;
        self.frame_started = state.frame_started;
        self.device_width = state.device_width;
        self.device_height = state.device_height;
        self.scene = state.scene;
        self.file_pages = state.file_pages;
        self.page_payload = state.page_payload;
        self.recording_start = state.recording_start;
        self.grid = state.grid;
        self.device_file = state.device_file;
        self.device_kind = state.device_kind;
        self.page_count = state.page_count;
    }

    /// Open a file-backed device. Outside a host boundary this is exactly
    /// the historical single-slot behavior: resize the active state and
    /// install the output identity. Inside a host boundary the embedder's
    /// surface is first banked whole, so switching devices mid-render does
    /// not resize or overwrite the scene the host is contractually rendering.
    pub fn open_file_device(
        &mut self,
        filename: String,
        width: f64,
        height: f64,
        kind: DeviceKind,
    ) {
        // A host capture banks its rendering context in the numbered
        // table exactly as a file device does.
        let current_index = self.current_device - 1;
        while self.device_slots.len() <= current_index {
            self.device_slots.push(DeviceSlot::Free);
        }
        let banked = self.take_device_state();
        self.device_slots[current_index] = DeviceSlot::Banked(Box::new(banked));
        // A new device starts from GInit's parameter set exactly as GNU's
        // baseCallback(GE_InitState) arranges — nothing leaks from the
        // device it displaced.
        self.layout = LayoutState::default();
        self.overrides.clear();
        self.pending_mfg_before_first_plot = false;
        self.set_device_size(width, height);
        if let DeviceKind::PostScript {
            x_offset, y_offset, ..
        } = kind
        {
            self.layout
                .set_device_origin(f64::from(x_offset), f64::from(y_offset));
        } else {
            self.layout.set_device_origin(0.0, 0.0);
        }
        self.device_file = Some(filename);
        self.device_kind = kind;
        self.file_pages.clear();
        self.page_payload = 0;
        self.recording_start = None;
        self.frame_started = false;
        self.activate_free_slot();
    }

    /// Assign the existing scene a device number without discarding any
    /// pending geometry, layout or par() settings installed before plotting.
    pub fn activate_default_surface(&mut self) {
        if self.current_device != 1 || self.reopen_host_device() {
            return;
        }
        self.device_slots[0] = DeviceSlot::Banked(Box::new(Self::new().take_device_state()));
        self.activate_free_slot();
    }

    /// Drawing after graphics.off() starts another capture in the same
    /// boundary. Queries alone must leave the null device selected.
    pub fn reopen_host_device(&mut self) -> bool {
        if self.current_device != 1
            || self
                .host_boundary
                .as_ref()
                .is_none_or(|b| b.number.is_some())
        {
            return false;
        }
        self.device_slots[0] = DeviceSlot::Free;
        self.activate_free_slot();
        self.host_boundary = Some(HostBoundaryState {
            suspended_bytes: self.host_boundary.as_ref().map_or(0, |b| b.suspended_bytes),
            number: Some(self.current_device),
            closed: None,
        });
        true
    }

    fn activate_free_slot(&mut self) {
        // GNU's slot allocation exactly as devices.c GEaddDevice arranges:
        // the new device takes the lowest free slot at or above device
        // number 2, extending the table when every slot is occupied.
        let mut slot = 1;
        while slot < self.device_slots.len() && !matches!(self.device_slots[slot], DeviceSlot::Free)
        {
            slot += 1;
        }
        if slot == self.device_slots.len() {
            self.device_slots.push(DeviceSlot::Free);
        }
        self.device_slots[slot] = DeviceSlot::Current;
        self.current_device = slot + 1;
    }

    /// The R-visible .Devices list keeps closed slots as empty strings
    /// until a later open reuses their numbers.
    pub fn device_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        (1..=self.device_slots.len().max(1)).map(|number| {
            if self.device_number_open(number) {
                self.device_number_name(number)
            } else {
                ""
            }
        })
    }

    /// The R-level number of the current device — 1 is the null device.
    pub fn current_device_number(&self) -> usize {
        self.current_device
    }

    /// GNU's driver name for one device kind exactly as dev.cur() and
    /// dev.list() expose it through their names attribute.
    pub fn device_kind_name(kind: &DeviceKind) -> &'static str {
        match kind {
            DeviceKind::Svg => "svg",
            DeviceKind::Png | DeviceKind::PngRaster { .. } => "png",
            DeviceKind::Pdf { .. } => "pdf",
            DeviceKind::PostScript { .. } => "postscript",
        }
    }

    /// The current device's driver name — "null device" for device 1.
    pub fn current_device_name(&self) -> &'static str {
        self.device_number_name(self.current_device)
    }

    /// True while one device number is open — device 1 (the null device)
    /// is permanently open exactly as GNU's slot zero.
    pub fn device_number_open(&self, number: usize) -> bool {
        if number == 1 {
            return true;
        }
        matches!(
            self.device_slots.get(number - 1),
            Some(DeviceSlot::Current | DeviceSlot::Banked(_))
        )
    }

    /// The open file-device numbers in ascending slot order — GNU's
    /// dev.list() lattice without the null device.
    pub fn open_file_device_numbers(&self) -> Vec<usize> {
        self.device_slots
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, slot)| !matches!(slot, DeviceSlot::Free))
            .map(|(index, _)| index + 1)
            .collect()
    }

    /// GNU's nextDevice scan exactly as devices.c arranges: forward from
    /// the given number wrapping to the lowest open device, the null
    /// device never scanning in — 1 when no file device is open at all.
    pub fn scan_next_device(&self, from: usize) -> usize {
        let open = self.open_file_device_numbers();
        if open.is_empty() {
            return 1;
        }
        open.iter()
            .copied()
            .find(|&number| number > from)
            .unwrap_or(open[0])
    }

    /// GNU's prevDevice scan exactly as devices.c arranges: backward
    /// from the given number wrapping to the highest open device.
    pub fn scan_prev_device(&self, from: usize) -> usize {
        let open = self.open_file_device_numbers();
        if open.is_empty() {
            return 1;
        }
        open.iter()
            .copied()
            .rev()
            .find(|&number| number < from)
            .unwrap_or(*open.last().unwrap_or(&1))
    }

    /// The driver name one open device number carries in dev.list()'s
    /// names attribute.
    pub fn device_number_name(&self, number: usize) -> &'static str {
        if number == 1 {
            return "null device";
        }
        if self.host_boundary.as_ref().and_then(|b| b.number) == Some(number) {
            return "rport";
        }
        match self.device_slots.get(number - 1) {
            Some(DeviceSlot::Current) if self.device_file.is_none() => "rport",
            Some(DeviceSlot::Banked(state)) if state.device_file.is_none() => "rport",
            Some(DeviceSlot::Current) => Self::device_kind_name(&self.device_kind),
            Some(DeviceSlot::Banked(state)) => Self::device_kind_name(&state.device_kind),
            _ => "null device",
        }
    }

    /// Transfer the pending output to the close path without cloning the
    /// recording. A lookup of an idle slot or host surface changes nothing.
    /// The caller must finish the close even on serialization failure.
    pub fn take_device_render_parts(
        &mut self,
        which: usize,
    ) -> Option<(String, DeviceKind, Vec<Scene>, Scene)> {
        match self.device_slots.get_mut(which.checked_sub(1)?)? {
            DeviceSlot::Current => {
                let file = self.device_file.take()?;
                self.page_payload = 0;
                Some((
                    file,
                    self.device_kind.clone(),
                    std::mem::take(&mut self.file_pages),
                    take_scene(&mut self.scene),
                ))
            }
            DeviceSlot::Banked(state) => {
                let file = state.device_file.take()?;
                state.page_payload = 0;
                Some((
                    file,
                    state.device_kind.clone(),
                    std::mem::take(&mut state.file_pages),
                    take_scene(&mut state.scene),
                ))
            }
            DeviceSlot::Free => None,
        }
    }

    /// GNU's removeDevice exactly as devices.c arranges: closing an idle
    /// device leaves the current one untouched, while closing the current
    /// device selects the next open device in the forward wrap scan,
    /// falling back to the null device. The caller serializes and writes
    /// the closing device's pending output first — this is the state
    /// half of the close. Returns the new current device number.
    pub fn finish_device_close(&mut self, which: usize) -> usize {
        if which < 2 || !self.device_number_open(which) {
            // GNU's killDevice silently ignores invalid or idle numbers.
            return self.current_device;
        }
        let closing = std::mem::replace(&mut self.device_slots[which - 1], DeviceSlot::Free);
        let next = self.scan_next_device(which);
        if let Some(boundary) = &mut self.host_boundary
            && boundary.number == Some(which)
        {
            boundary.number = None;
            match closing {
                DeviceSlot::Banked(state) => {
                    boundary.closed = Some((state.page_count, state.scene))
                }
                DeviceSlot::Current if next == 1 => {
                    // Preserve the scene for rasterization even after an
                    // explicit close. Queries now see the null device.
                    self.current_device = 1;
                    self.device_slots[0] = DeviceSlot::Current;
                    return 1;
                }
                DeviceSlot::Current => {
                    boundary.closed = Some((self.page_count, take_scene(&mut self.scene)))
                }
                DeviceSlot::Free => unreachable!(),
            }
        }
        if which != self.current_device {
            return self.current_device;
        }
        if next != 1 {
            let state = std::mem::replace(&mut self.device_slots[next - 1], DeviceSlot::Current);
            if let DeviceSlot::Banked(state) = state {
                self.restore_device_state(*state);
            }
            self.current_device = next;
            return next;
        }
        if matches!(self.device_slots.first(), Some(DeviceSlot::Banked(_))) {
            let state = std::mem::replace(&mut self.device_slots[0], DeviceSlot::Current);
            if let DeviceSlot::Banked(state) = state {
                self.restore_device_state(*state);
            }
        } else {
            self.set_device_size(504.0, 504.0);
            self.file_pages.clear();
            self.page_payload = 0;
            self.recording_start = Some(0);
            self.frame_started = false;
            self.device_file = None;
            if self.device_slots.is_empty() {
                self.device_slots.push(DeviceSlot::Current);
            } else {
                self.device_slots[0] = DeviceSlot::Current;
            }
        }
        self.current_device = 1;
        1
    }

    /// GNU's selectDevice for the numbered table: an open device swaps
    /// its banked context with the active one exactly as devices.c
    /// deactivates the old current and activates the new; invalid or
    /// idle numbers fall through the forward wrap scan exactly as GNU's
    /// recursion arranges. Returns the selected device number.
    pub fn select_device(&mut self, which: usize) -> usize {
        if which >= 1 && self.device_number_open(which) {
            if which == self.current_device {
                return which;
            }
            let current_index = self.current_device - 1;
            while self.device_slots.len() <= current_index {
                self.device_slots.push(DeviceSlot::Free);
            }
            let banked = self.take_device_state();
            self.device_slots[current_index] = DeviceSlot::Banked(Box::new(banked));
            let state = std::mem::replace(&mut self.device_slots[which - 1], DeviceSlot::Current);
            if let DeviceSlot::Banked(state) = state {
                self.restore_device_state(*state);
            }
            self.current_device = which;
            return which;
        }
        // GNU recurses selectDevice(nextDevice(devNum)) for invalid and
        // idle numbers — the scan wraps to the lowest open device and
        // lands on the null device when no file device is open.
        let next = self.scan_next_device(which);
        if next == which {
            return which;
        }
        self.select_device(next)
    }

    /// A capture may be current, banked behind a file, or explicitly
    /// closed. Never return the file's scene as an interactive result.
    fn capture(&self) -> (u32, &Scene) {
        if let Some(boundary) = &self.host_boundary {
            if let Some((page, scene)) = &boundary.closed {
                return (*page, scene);
            }
            let number = boundary.number.unwrap_or(1);
            if let Some(DeviceSlot::Banked(state)) = self.device_slots.get(number - 1) {
                return (state.page_count, &state.scene);
            }
        }
        (self.page_count, &self.scene)
    }

    pub fn host_surface_scene(&self) -> &Scene {
        self.capture().1
    }

    pub fn host_surface_progress(&self) -> (u32, usize) {
        let (page, scene) = self.capture();
        (page, scene.operations().len())
    }

    /// Map user coordinates onto device raster units exactly as GNU's
    /// GConvert for the plot region: linear in usr across the plot
    /// rectangle, y flipping bottom-up into the y-down raster.
    /// Non-finite or zero-span usr yields the degenerate edge exactly
    /// as far as the caller cares — primitives clip regardless.
    pub fn user_to_device(&self, x: f64, y: f64) -> (f32, f32) {
        // The state cascade exactly as every other consumer — plot.window's
        // usr rides in overrides, and layout has no opinion of its own;
        // querying layout directly here missed every plot.window call.
        let usr = match self.query("usr") {
            Some(ParValue::Real(values)) if values.len() == 4 => values,
            _ => vec![0.0, 1.0, 0.0, 1.0],
        };
        // GNU's GConvert maps log axes through logusr: par("usr") already
        // reports the log10 limits, so the data value is log10'd here.
        let x = if self.logical_override("xlog") {
            x.log10()
        } else {
            x
        };
        let y = if self.logical_override("ylog") {
            y.log10()
        } else {
            y
        };
        let plot = self.layout.regions().plot;
        let x_frac = (x - usr[0]) / (usr[1] - usr[0]);
        let y_frac = (y - usr[2]) / (usr[3] - usr[2]);
        let x_dev = plot[0] + x_frac * (plot[2] - plot[0]);
        let y_dev = plot[3] - y_frac * (plot[3] - plot[1]);
        (x_dev as f32, y_dev as f32)
    }

    /// Install the device raster geometry and refresh the cascade
    /// exactly as a device replacement does.
    pub fn set_device_size(&mut self, width: f64, height: f64) {
        self.device_width = width;
        self.device_height = height;
        self.layout.set_device_size(width, height);
        self.layout.refresh(self.cexbase(), self.mex(), 1.0);
        self.scene = Scene::with_byte_limit(
            width.round().max(1.0) as u32,
            height.round().max(1.0) as u32,
            SCENE_BYTE_LIMIT,
        );
        self.recording_start = self.recording_start.map(|_| 0);
        self.grid = GridState::default();
    }

    /// GNU graphics.c GMode clears new on entry to base drawing mode,
    /// even when no marks are emitted. Only plot.new advances the figure.
    pub fn begin_drawing(&mut self) {
        if self.frame_started {
            self.overrides.remove("new");
        }
    }

    pub fn frame_started(&self) -> bool {
        self.frame_started
    }

    fn cexbase(&self) -> f64 {
        self.real_override("cex", 1.0)
    }

    fn mex(&self) -> f64 {
        self.real_override("mex", 1.0)
    }

    pub fn logical_override(&self, name: &str) -> bool {
        match self.overrides.get(name) {
            Some(ParValue::Logical(values)) if values.first().is_some_and(|v| *v != 0) => true,
            _ => default_logical(name).unwrap_or(false),
        }
    }

    fn real_override(&self, name: &str, fallback: f64) -> f64 {
        match self.overrides.get(name) {
            Some(ParValue::Real(values)) if values.len() == 1 && values[0].is_finite() => values[0],
            Some(ParValue::Integer(values)) if values.len() == 1 && values[0] != i32::MIN => {
                f64::from(values[0])
            }
            _ => fallback,
        }
    }

    /// GNU's par.c page logic exactly: with `new` set the next plot
    /// starts a page only when no frame ever began; otherwise the
    /// layout's wrap position decides.
    pub fn starts_new_page(&self) -> bool {
        if self.logical_override("new") {
            !self.frame_started
        } else {
            self.layout.starts_new_page()
        }
    }

    /// Read a parameter exactly as par("name") — layout-owned names
    /// cascade, page computes, everything else reads the override or
    /// GNU's default.
    pub fn set_axp(&mut self, horizontal: bool, axp: [f64; 3]) {
        self.layout.set_axp(horizontal, axp);
    }

    /// Install one axis' GScale result exactly as GScale stores usr,
    /// logusr and the GAxisPars coverage. `usr` is kept in par("usr")'s
    /// presentation (logusr on log axes).
    pub fn set_axis_scale(&mut self, is_x: bool, scale: &super::axis_scales::AxisScale) {
        let log = self.logical_override(if is_x { "xlog" } else { "ylog" });
        let mut usr = match self.query("usr") {
            Some(ParValue::Real(values)) if values.len() == 4 => values,
            _ => vec![0.0, 1.0, 0.0, 1.0],
        };
        let pair = if log { scale.logusr } else { scale.usr };
        self.layout.map_window(is_x, pair, log);
        let offset = if is_x { 0 } else { 2 };
        usr[offset] = pair[0];
        usr[offset + 1] = pair[1];
        self.overrides.insert("usr".into(), ParValue::Real(usr));
        self.layout.set_axp(is_x, scale.axp);
    }

    /// The device's nominal pointsize (`ps` before any par(ps=)).
    pub fn device_pointsize(&self) -> f64 {
        self.layout.pointsize()
    }

    /// Install the device's nominal pointsize at construction exactly as
    /// the device's `cra`/`startps` fields arrange.
    pub fn set_device_pointsize(&mut self, pointsize: f64) {
        self.layout.set_pointsize(pointsize);
        self.layout.refresh(self.cexbase(), self.mex(), 1.0);
    }

    /// The device's background exactly as GInit's `bg = dev->startfill`.
    fn device_background_name(&self) -> &'static str {
        if self.device_file.is_none() {
            return "transparent";
        }
        match &self.device_kind {
            DeviceKind::Png | DeviceKind::PngRaster { .. } | DeviceKind::Svg => "white",
            DeviceKind::Pdf { .. } => "transparent",
            DeviceKind::PostScript { bg, .. } => {
                if bg.a == 0 {
                    "transparent"
                } else if *bg == Color::WHITE {
                    "white"
                } else {
                    "transparent"
                }
            }
        }
    }

    pub fn query(&self, name: &str) -> Option<ParValue> {
        match name {
            "ps" => Some(
                self.overrides
                    .get("ps")
                    .cloned()
                    .unwrap_or_else(|| ParValue::Integer(vec![self.layout.pointsize() as i32])),
            ),
            "bg" => Some(
                self.overrides
                    .get("bg")
                    .cloned()
                    .unwrap_or_else(|| ParValue::String(self.device_background_name().into())),
            ),
            "cxy" => {
                let usr = match self.query("usr") {
                    Some(ParValue::Real(values)) if values.len() == 4 => values,
                    _ => vec![0.0, 1.0, 0.0, 1.0],
                };
                // GNU reads dpptr->usr — data units, 10^logusr on log axes.
                let lin = |v: f64, log: bool| if log { 10f64.powf(v) } else { v };
                let xlog = self.logical_override("xlog");
                let ylog = self.logical_override("ylog");
                Some(self.layout.query_cxy([
                    lin(usr[0], xlog),
                    lin(usr[1], xlog),
                    lin(usr[2], ylog),
                    lin(usr[3], ylog),
                ]))
            }
            "page" => Some(ParValue::Logical(vec![i32::from(self.starts_new_page())])),
            "new" => Some(ParValue::Logical(vec![i32::from(
                self.logical_override("new"),
            )])),
            "cex" => Some(ParValue::Real(vec![self.cexbase()])),
            "mex" => Some(ParValue::Real(vec![self.mex()])),
            "lwd" => Some(ParValue::Real(vec![self.real_override("lwd", 1.0)])),
            "font" | "font.lab" | "font.main" | "font.sub" | "font.axis" => {
                Some(self.overrides.get(name).cloned().unwrap_or_else(|| {
                    ParValue::Integer(vec![if name == "font.main" { 2 } else { 1 }])
                }))
            }
            "lty" | "xaxs" | "yaxs" | "xaxt" | "yaxt" => {
                let default = match name {
                    "lty" => "solid",
                    "xaxs" | "yaxs" => "r",
                    _ => "s",
                };
                Some(
                    self.overrides
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| ParValue::String(default.into())),
                )
            }
            _ => {
                if let Some(value) = self.layout.query(name) {
                    return Some(value);
                }
                if let Some(value) = self.overrides.get(name) {
                    return Some(value.clone());
                }
                gnu_default(name)
            }
        }
    }

    /// Apply a parameter exactly as GNU's Specify/Specify2 cascade —
    /// region-coupled names drive the layout, mfrow rewrites cex/mex,
    /// mfg establishes the implicit new, and everything else is plain
    /// override storage. Warnings surface as strings exactly as GNU's
    /// mfg nr/nc mismatches.
    pub fn apply(&mut self, name: &str, value: &ParValue) -> LayoutResult<Vec<String>> {
        let cexbase = self.cexbase();
        let mex = self.mex();
        let mut warnings = Vec::new();
        match name {
            "usr" => {
                if let ParValue::Real(limits) = value
                    && limits.len() == 4
                {
                    self.layout.map_window(
                        true,
                        [limits[0], limits[1]],
                        self.logical_override("xlog"),
                    );
                    self.layout.map_window(
                        false,
                        [limits[2], limits[3]],
                        self.logical_override("ylog"),
                    );
                }
                self.overrides.insert(name.to_owned(), value.clone());
            }
            "mai" => self.layout.set_mai(value, cexbase, mex, 1.0)?,
            "mar" => self.layout.set_mar(value, cexbase, mex, 1.0)?,
            "oma" => self.layout.set_oma(value, cexbase, mex, 1.0)?,
            "omi" => self.layout.set_omi(value, cexbase, mex, 1.0)?,
            "omd" => self.layout.set_omd(value, cexbase, mex, 1.0)?,
            "fig" => self.layout.set_fig(value, cexbase, mex, 1.0)?,
            "fin" => self.layout.set_fin(value, cexbase, mex, 1.0)?,
            "pin" => self.layout.set_pin(value, cexbase, mex, 1.0)?,
            "plt" => self.layout.set_plt(value, cexbase, mex, 1.0)?,
            "pty" => {
                if let ParValue::String(text) = value {
                    self.layout.set_pty(text)?;
                } else {
                    return Err("invalid value specified for graphical parameter \"pty\"".into());
                }
            }
            "xaxp" | "yaxp" => {
                if let ParValue::Real(values) = value
                    && values.len() == 3
                {
                    self.layout
                        .set_axp(name == "xaxp", [values[0], values[1], values[2]]);
                }
            }
            "mfrow" | "mfcol" => {
                let (nrow, ncol) = self.layout.set_mfrow(value, name == "mfcol")?;
                let cex = LayoutState::split_cex(nrow, ncol);
                self.overrides
                    .insert("cex".into(), ParValue::Real(vec![cex]));
                self.overrides
                    .insert("mex".into(), ParValue::Real(vec![1.0]));
            }
            "mfg" => {
                warnings = self.layout.set_mfg(value, cexbase, mex, 1.0)?;
                self.overrides
                    .insert("new".into(), ParValue::Logical(vec![1]));
                self.pending_mfg_before_first_plot = !self.frame_started;
            }
            "mex" => {
                let new_mex = self.layout.check_mex(value)?;
                self.overrides
                    .insert("mex".into(), ParValue::Real(vec![new_mex]));
                self.layout.refresh(cexbase, new_mex, 1.0);
            }
            "cex" => {
                let values = match value {
                    ParValue::Real(v) if v.len() == 1 => v[0],
                    ParValue::Integer(v) | ParValue::Logical(v) if v.len() == 1 => f64::from(v[0]),
                    _ => {
                        return Err(
                            "invalid value specified for graphical parameter \"cex\"".into()
                        );
                    }
                };
                self.overrides
                    .insert("cex".into(), ParValue::Real(vec![values]));
                // Specify sets cexbase but leaves the current character and
                // line yardsticks in place until GReset (e.g. mex or a new frame).
            }
            "new" => {
                let truthy = match value {
                    ParValue::Logical(values) | ParValue::Integer(values) => {
                        values.first().is_some_and(|v| *v != 0)
                    }
                    _ => {
                        return Err(
                            "invalid value specified for graphical parameter \"new\"".into()
                        );
                    }
                };
                // GNU keeps the implicit `new=TRUE` established by
                // par(mfg=) on an unused device; the first GNewPlot
                // still resets to cell 1.
                let forced = !self.frame_started && self.pending_mfg_before_first_plot && !truthy;
                self.overrides.insert(
                    "new".into(),
                    ParValue::Logical(vec![i32::from(truthy || forced)]),
                );
            }
            _ => {
                self.overrides.insert(name.to_owned(), value.clone());
            }
        }
        Ok(warnings)
    }

    /// GNewPlot exactly as the old world's prepare half — the clone
    /// means a failed region check consumes neither cell nor page.
    /// Returns the candidate regions, whether the page clears, and the
    /// transition to commit after validation.
    pub fn prepare_plot_figure(&mut self) -> (Regions, bool, PlotFigureTransition) {
        let cexbase = self.cexbase();
        let mex = self.mex();
        if self.logical_override("new") && self.frame_started {
            return (
                self.layout.regions(),
                false,
                PlotFigureTransition {
                    layout: None,
                    pending_mfg_before_first_plot: self.pending_mfg_before_first_plot,
                },
            );
        }
        let mut layout = self.layout.clone();
        let mut pending = self.pending_mfg_before_first_plot;
        let clear = if !self.frame_started {
            pending = false;
            layout.begin_first_figure(cexbase, mex, 1.0)
        } else {
            layout.begin_figure(cexbase, mex, 1.0)
        };
        let regions = layout.regions();
        (
            regions,
            clear,
            PlotFigureTransition {
                layout: Some(layout),
                pending_mfg_before_first_plot: pending,
            },
        )
    }

    /// Check the candidate before consuming a page or advancing a panel.
    pub fn validate_plot_figure(&self, transition: &PlotFigureTransition) -> LayoutResult<()> {
        transition
            .layout
            .as_ref()
            .unwrap_or(&self.layout)
            .validate_plot()
    }

    /// Commit after the candidate regions validate — the frame has
    /// now begun exactly as GNU's device flag.
    pub fn commit_plot_figure(&mut self, transition: PlotFigureTransition) {
        if let Some(layout) = transition.layout {
            self.layout = layout;
            self.pending_mfg_before_first_plot = transition.pending_mfg_before_first_plot;
        }
        self.frame_started = true;
    }
}

#[cfg(test)]
mod grid_display_list_tests {
    use super::*;

    #[test]
    fn grid_graph_charge_follows_page_owners_and_replay_is_independent() {
        let mut heap = Heap::new();
        let baseline = heap.payload_bytes();
        let record = |heap: &mut Heap| {
            let mut bytes = Vec::with_capacity(1024);
            bytes.push(1);
            GridState::record(heap, "draw".to_owned(), Some("first".to_owned()), bytes)
        };
        heap.limits.memory_cap_bytes = Some(baseline + 1023);
        assert!(record(&mut heap).is_err());
        assert_eq!(heap.payload_bytes(), baseline);
        assert!(heap.graphics.grid.named_grob("first").is_none());
        heap.limits.memory_cap_bytes = None;
        record(&mut heap).unwrap();
        let retained = heap.payload_bytes();
        assert!(retained >= baseline + 1024);
        assert_eq!(heap.graphics.grid.recorded_commands().len(), 1);
        let snapshot = heap.graphics.grid.clone();
        heap.graphics.set_display_list_recording(false);
        assert!(heap.graphics.grid.recorded_commands().is_empty());
        assert!(heap.graphics.grid.named_grob("first").is_some());
        heap.graphics.set_display_list_recording(true);
        assert!(heap.graphics.grid.recorded_commands().is_empty());
        record(&mut heap).unwrap();
        assert_eq!(heap.graphics.grid.recorded_commands().len(), 1);
        assert!(heap.payload_bytes() > retained);
        heap.graphics.clear_scene();
        assert!(heap.graphics.grid.named_grob("first").is_none());
        let scene_bytes = heap.graphics.scene_bytes();
        assert!(scene_bytes > 0);
        assert_eq!(heap.payload_bytes(), retained + scene_bytes);
        drop(snapshot);
        assert_eq!(heap.payload_bytes(), baseline + scene_bytes);
    }
}
