//! An on-screen touchpad (fork feature, issue #17): with it on, two floating islands sit over
//! the model — a pad island a finger slides on to move a cursor precisely without covering the
//! point picked, and a button island with mouse buttons and latching CTRL/SHIFT. The rest of
//! the screen keeps its normal touch behaviour.
//!
//! Gestures:
//! - slide one finger on the pad: the cursor follows, faster than the finger (the gain is
//!   adjustable behind the sensitivity chip above the pad);
//! - tap the pad: a primary click at the cursor (select, place a point, …);
//! - double-tap and hold the second tap down, then slide: drag at the cursor (move an element,
//!   or the app's own selection box from empty space);
//! - hold LEFT and slide on the pad: the same drag, with a real button held; a RIGHT tap
//!   right-clicks at the cursor (menu, Delete, end a tool), sliding RIGHT right-drags, and
//!   holding RIGHT still opens a pie menu at the cursor: slide towards a slice (MULTI, DEL,
//!   DIM, TRIM, UNDO, ESC) and lift to run it, lift in the centre for SEARCH (the app's
//!   command search), slide back to the centre and lift to cancel;
//! - the pie also replaces the buttons outright: holding one finger still on the model
//!   itself (touch mode, pad on or off) opens it at the touch point, so no island is
//!   needed. That finger's press is held back while the gesture decides — a tap, a slide
//!   past the hold slop or a second finger hands it to the app untouched (tap select,
//!   orbit/box drag, two-finger right-click and zoom all keep working), and only a still
//!   hold (0.45 s, the islands' drift allowance) becomes the pie, taking the gesture
//!   upstream's Select Other would have armed on lift. MULTI is a sticky multi-select toggle: while it is on, selection clicks
//!   carry SHIFT (additive) and a MULTI chip shows below the toolbar, until the slice
//!   is picked again. It is session-only and survives switching the pad off;
//! - CTRL/SHIFT latch: clicks and drags carry the modifier (add/toggle selection) until tapped
//!   off or the pad is switched off;
//! - two-finger tap on the pad: a right-click at the cursor; two-finger slide: scroll (wheel)
//!   at the cursor, so the view zooms;
//! - the pad island resizes by its top and left handles; the button island moves by its BUTTONS
//!   grip and docks to the screen edges (double-tap the grip to put it back beside the pad);
//! - a third island, MACRO, compact (176 wide, three-column grid, twelve cells,
//!   three rows showing and expandable to four): the top row is fixed to the
//!   profile's three most recent commands (a tap runs one and brings it to the
//!   front; a long press does nothing there), the nine below are customizable —
//!   a tap fires the slot (a chord, or an app command), a long press opens the
//!   command picker for that slot, every chord and every app command,
//!   searchable. Preferences › Pen & Touch › Touchpad › Macro toolbar edits
//!   the same nine per profile (Change / Clear / Reset, the recent row shown
//!   locked). The footer's Commands runs one outright, Flip swaps the macro and
//!   button islands' sides and Attach locks them together (only explicitly;
//!   proximity never attaches, and islands never overlap). Docked to a side it
//!   still slides up and down; dragging well inward undocks it. Two macro
//!   profiles, model and sketch, switch automatically with the app's mode on
//!   Auto (the grip names the active one), and each keeps its own recent row,
//!   like the whole board;
//! - the settings button on the pad's edge opens Preferences at Pen & Touch ›
//!   Touchpad, scrolled to the section where the touchpad settings live
//!   (opacity 20-100%, sensitivity, pad size, magnifier,
//!   haptics, laptop, profile, macro dock) — no separate mod menu. Island colours
//!   follow the UI theme, faded by the opacity setting;
//! - while a pad finger is down, a magnifier bubble above the cursor shows the canvas
//!   around it at twice size (a throttled screenshot crop, a frame or two behind), kept
//!   below the toolbar and inside the canvas, flipping under the cursor near the top.
//!   Pad touch only, never a direct touch on the model, and only once the pad finger
//!   has stayed within 1 cm for the magnifier delay (0.5 s by default, adjustable in
//!   Preferences), so a quick pad slide does not flash it; leaving the 1 cm
//!   circle before the delay is up restarts the circle where the finger is. Once the
//!   bubble is up, moving the cursor more than 10 mm from where it settled takes it
//!   down again, until the finger settles within a fresh 1 cm circle for the delay;
//! - the cursor accelerates like a real touchpad's: slow slides move it finely, fast slides
//!   throw it further, and the sensitivity setting scales the whole curve;
//! - taps, latches, docking and the pie ask the host for a short vibration ([`Haptic`]);
//! - the LAPTOP chip switches to the half-open foldable layout: the model keeps the top half,
//!   the pad fills the bottom half between the button and macro columns, a hinge line marks
//!   the fold, and the cursor stays above it. The top handle moves the split. Posture is not
//!   detected (the host has no folding-feature API), so the chip is the switch.
//!
//! The islands eat their fingers' touch events (and the pointer events egui-winit makes of the
//! first finger) and put mouse events at the cursor in their place, before the app sees the
//! frame (`Shell::raw_input_hook`). The caller also drops the islands' fingers from the raw
//! pointer stream and spoils the multi-finger tap tracker, so an island gesture never also pans
//! the view, right-clicks where the fingers are, or undoes. Latched modifiers go out as
//! `Event::ModifiersChanged`, so the app reads them as held keys for the whole frame.
//!
//! The pad's size, the gain, whether the sensitivity slider is showing, the dismissed hint,
//! both islands' places, the macro slots and whether their island shows, and the laptop
//! layout and its split are settings: [`Touchpad::settings`] serializes them for eframe
//! storage (under [`STORAGE_KEY`]) and [`Touchpad::restore_settings`] reads them back at
//! startup, so they survive a restart. Whether the pad is on, the latched modifiers and the
//! cursor are not settings and always start fresh.

use std::sync::{Arc, Mutex};

use egui::{Color32, Event, Modifiers, PointerButton, Pos2, Rect, Stroke, TouchId, TouchPhase, Vec2};

/// Where the touchpad settings live in eframe storage, beside the prefs and the MCP host's.
pub const STORAGE_KEY: &str = "android_touchpad";

/// Cursor points per finger point, until the sensitivity slider changes it.
const DEFAULT_GAIN: f32 = 1.6;
const GAIN_RANGE: (f32, f32) = (0.7, 2.4);
/// The pad island's size as a share of the screen: height and width, and their limits. The
/// width is also capped so the two islands keep their gaps from each other and the edges.
const PAD_HEIGHT: f32 = 0.42;
const PAD_HEIGHT_RANGE: (f32, f32) = (0.25, 0.65);
const PAD_WIDTH: f32 = 0.72;
const PAD_WIDTH_RANGE: (f32, f32) = (0.35, 1.0);
/// Gap between an island and the screen edge, and between the islands.
const EDGE: f32 = 12.0;
const GAP: f32 = 12.0;
/// The button island: its width, and the rows' heights (grip, LEFT, RIGHT, separator, CTRL,
/// SHIFT) with the padding and gaps between them.
const BTN_W: f32 = 80.0;
const BTN_PAD: f32 = 8.0;
const BTN_GAP: f32 = 6.0;
const GRIP_H: f32 = 28.0;
const MOUSE_H: f32 = 52.0;
const SEP_H: f32 = 8.0;
const MOD_H: f32 = 44.0;
/// A grip drag released this near an edge docks to it.
const DOCK_SNAP: f32 = 30.0;
/// A tap: at most this long, in seconds, and the finger straying at most [`TAP_SLOP`] points.
const TAP_TIME: f64 = 0.35;
const TAP_SLOP: f32 = 12.0;
/// A two-finger tap may take a little longer and stray a little further, as the global one does.
const TWO_TAP_TIME: f64 = 0.4;
const TWO_TAP_SLOP: f32 = 16.0;
/// The second tap of a double-tap lands within this of the first tap's lift, in seconds, and
/// dragging starts once it has slid [`DRAG_SLOP`] points.
const DOUBLE_TAP_TIME: f64 = 0.4;
const DRAG_SLOP: f32 = 10.0;
/// The toggle button's size, in points: finger-sized.
const TOGGLE: Vec2 = Vec2::new(72.0, 56.0);
/// The sensitivity chip's size, above the pad's top-left corner.
const CHIP: Vec2 = Vec2::new(84.0, 34.0);
/// The macro island, compact as approved in the v3.3 simulation: 176 points wide,
/// a header, a three-column grid of twelve slots (three rows showing, expandable to
/// four), and a footer with Commands / Flip / Attach.
const MAC_W: f32 = 176.0;
const MAC_H: f32 = 44.0;
const MAC_HEADER: f32 = 36.0;
const MAC_FOOTER: f32 = 36.0;
const MAC_COLS: usize = 3;
const MAC_SLOTS: usize = 12;
/// The board's top row: the profile's most recent commands, fixed. Below it,
/// the customizable slots.
const MAC_RECENT: usize = 3;
const MAC_CUSTOM: usize = MAC_SLOTS - MAC_RECENT;
/// The islands' opacity range (Preferences slider, 20-100%).
const OPACITY_RANGE: (f32, f32) = (0.2, 1.0);
/// Holding RIGHT (or a finger on the model) still this long, in seconds, opens the
/// pie: a normal long press, not adjustable. Holding a macro this long cycles it.
const PIE_HOLD: f64 = 0.45;
/// The magnifier's delay, in seconds: a pad finger must stay within
/// [`MAGNIFIER_CM`] this long before the bubble appears, so quick pad slides do not
/// flash it. The settings panel adjusts it within [`MAGNIFIER_DELAY_RANGE`].
const MAGNIFIER_DELAY: f64 = 0.5;
const MAGNIFIER_DELAY_RANGE: (f32, f32) = (0.25, 1.0);
const MACRO_HOLD: f64 = 0.55;
/// A held finger may stray this far, in points, and still count as held still. Much wider
/// than [`TAP_SLOP`]: a real finger's contact centroid wanders while it settles and while
/// the foldable is gripped like a gamepad, and one jitter spike past the tap slop used to
/// kill the hold for good (RIGHT turned into a right-drag, a macro never cycled) — on device
/// the pie simply never opened. The button rows are 52 and 44 points tall, so this much
/// drift still lands on the same button, and it matches the pie's centre dead zone, so a
/// drifted finger does not steer the pie the moment it opens.
const HOLD_SLOP: f32 = 28.0;
/// The magnifier's circle, in centimetres: István's rule is that the bubble
/// appears only if the pad finger has not moved more than 1 cm within the
/// magnifier delay after touching the pad (leaving the circle restarts it where
/// the finger is), and once up it goes down again if the cursor moves more than
/// 10 mm from where it settled, until the finger settles anew. Converted to
/// points by the host's points-per-centimetre (see
/// [`Touchpad::set_canvas`]). This rule is the magnifier's alone: the pie opens on
/// a normal long press ( [`PIE_HOLD`], [`HOLD_SLOP`] drift), on the model or on
/// RIGHT, never from a pad slide.
const MAGNIFIER_CM: f32 = 1.0;
/// Points per centimetre at zoom 1: Android's scale factor is density/160, so a point
/// is 1/160 inch before the interface zoom, and 160/2.54 ≈ 63 points make a centimetre
/// (the 1 cm circle is ≈63 points). The host scales this by the zoom factor, so
/// the circle stays 1 cm of glass at any interface scale.
const POINTS_PER_CM: f32 = 160.0 / 2.54;
/// The pie's radius and its centre's dead zone, in points.
const PIE_R: f32 = 96.0;
const PIE_CENTRE: f32 = 28.0;
/// The laptop split's default share of the screen height above the hinge, and its limits.
const SPLIT: f32 = 0.5;
const SPLIT_RANGE: (f32, f32) = (0.35, 0.65);

/// A short vibration the host is asked for: a tap's click, a latch or macro cycle, a dock
/// snapping home, the pie opening or firing. The touchpad only queues them
/// ([`Touchpad::take_haptics`]); the Android host plays them through the activity.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Haptic {
    Tap,
    Latch,
    Snap,
    Pie,
}

impl Haptic {
    /// How long the vibration lasts, in milliseconds.
    pub fn millis(self) -> i64 {
        match self {
            Haptic::Tap => 12,
            Haptic::Latch => 18,
            Haptic::Snap => 25,
            Haptic::Pie => 20,
        }
    }
}

/// One macro the MACRO island can hold: its label and the key chord a tap sends, which is
/// the app's own default shortcut for the command, so a macro does what the key does
/// (including going to a focused text field, as the key would). Rebinding a command in
/// Preferences does not move its macro.
fn macro_def(index: u8) -> (&'static str, egui::Key, Modifiers) {
    let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
    let shift = Modifiers { shift: true, ..Modifiers::NONE };
    match index {
        1 => ("REDO", egui::Key::Y, ctrl),
        2 => ("ESC", egui::Key::Escape, Modifiers::NONE),
        3 => ("DEL", egui::Key::Delete, Modifiers::NONE),
        4 => ("REPEAT", egui::Key::R, shift),
        5 => ("DIM", egui::Key::D, Modifiers::NONE),
        6 => ("TRIM", egui::Key::T, Modifiers::NONE),
        7 => ("SEARCH", egui::Key::S, Modifiers::NONE),
        8 => ("ENTER", egui::Key::Enter, Modifiers::NONE),
        9 => ("LINE", egui::Key::L, Modifiers::NONE),
        10 => ("CIRCLE", egui::Key::C, Modifiers::NONE),
        11 => ("RECT", egui::Key::R, Modifiers::NONE),
        12 => ("SAVE", egui::Key::S, ctrl),
        _ => ("UNDO", egui::Key::Z, ctrl),
    }
}

/// How many chord macros the catalogue holds; the command picker lists these plus
/// every app command the host supplies.
const MACRO_COUNT: u8 = 13;

/// What one macro slot holds: a chord from the catalogue above, or an app command
/// by id (chosen in the command picker, run through the host).
#[derive(Clone, PartialEq, Eq, Debug)]
enum MacroSlot {
    Chord(u8),
    Command(String),
    /// A cleared customizable slot: a tap does nothing, a long press (or
    /// Preferences) assigns it again.
    Empty,
}

impl MacroSlot {
    fn encode(&self) -> String {
        match self {
            MacroSlot::Chord(index) => format!("c{}", index % MACRO_COUNT),
            MacroSlot::Command(id) => format!("cmd:{id}"),
            MacroSlot::Empty => "empty".to_string(),
        }
    }
    fn decode(text: &str) -> Option<MacroSlot> {
        let text = text.trim();
        if text == "empty" {
            return Some(MacroSlot::Empty);
        }
        if let Some(id) = text.strip_prefix("cmd:") {
            let id = id.trim();
            // Command ids are dotted words; anything else is not one.
            if !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
                return Some(MacroSlot::Command(id.to_string()));
            }
            return None;
        }
        // v2 stored bare catalogue indices.
        let index = text.strip_prefix('c').unwrap_or(text).parse::<u8>().ok()?;
        Some(MacroSlot::Chord(index % MACRO_COUNT))
    }
}

/// One app command the host offers the picker: its id (what runs), its label, and
/// the group (toolbar tab/panel) it is listed under.
#[derive(Clone, Debug)]
pub struct PickerCommand {
    pub id: String,
    pub label: String,
    pub group: String,
}

/// The command picker while it is open: assigning a macro slot, or running a
/// command outright (the footer's Commands button), with its search filter and
/// how far the list is scrolled, in rows.
struct Picker {
    slot: Option<u8>,
    filter: String,
    scroll: f32,
}

/// What a pie slice does: a macro's chord, or the sticky multi-select toggle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PieAction {
    Multi,
    Macro(u8),
}

/// The pie's slices, clockwise from the top: label and action, a macro slice sending the
/// same chord as the macro of that name. MULTI (sticky multi-select) took REPEAT's place
/// at the top, at the tester's word; REPEAT stays in the macro catalogue. The centre is
/// SEARCH (macro index 7).
const PIE_SLICES: [(&str, PieAction); 6] = [
    ("MULTI", PieAction::Multi),
    ("DEL", PieAction::Macro(3)),
    ("DIM", PieAction::Macro(5)),
    ("TRIM", PieAction::Macro(6)),
    ("UNDO", PieAction::Macro(0)),
    ("ESC", PieAction::Macro(2)),
];

/// The pie while it is open at the cursor.
struct Pie {
    centre: Pos2,
    /// Where slide steering measures from: RIGHT's landing place on the island, the
    /// pie's own centre for a canvas hold (the finger may have drifted within its
    /// 1 cm allowance, and that drift must not pre-steer the pie).
    steer_from: Pos2,
    /// The slice the RIGHT finger points at, if it has left the centre.
    selected: Option<usize>,
    /// The finger has left the centre once: lifting back in the centre cancels instead of
    /// running SEARCH.
    left_centre: bool,
}

/// Where the macro board lives: the floating island it started as, or docked fixed to a
/// screen side, opened and closed by an edge swipe from that side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dock {
    Floating,
    Left,
    Right,
}

/// What a finger on the islands is holding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Pad,
    Bal,
    Jobb,
    Ctrl,
    Shift,
    Grip,
    MacroGrip,
    Macro(u8),
    MacroClose,
    MacroExpand,
    MacroCmds,
    MacroFlip,
    MacroAttach,
    /// The settings button on the pad's edge: opens Preferences at the
    /// Touchpad section (the host drains `take_open_settings`).
    SettingsEdge,
    /// The command picker's close, its list (drag to scroll), and one row by
    /// index into the filtered entries.
    PickerClose,
    PickerList,
    PickerItem(u16),
    MacroChip,
    LaptopChip,
    ResizeHeight,
    ResizeWidth,
    Toggle,
    SensChip,
    SensSlider,
    HintClose,
    /// A finger held still on the model itself, its press held back while the gesture
    /// decides between the app's own touch (tap, drag, a second finger) and the pie.
    Canvas,
    /// A finger that landed while the pie is open: eaten, so steering the pie never
    /// also zooms or orbits.
    Ignored,
}

/// One finger on the islands.
struct Finger {
    id: TouchId,
    role: Role,
    /// Where it landed and where it is now, in points.
    landed: Pos2,
    at: Pos2,
    /// The furthest it has strayed from where it landed, in points.
    strayed: f32,
    /// For the grip: where inside the button island it grabbed.
    grab: Vec2,
    /// When it landed, on the caller's clock: the RIGHT and macro long presses time from it.
    since: f64,
    /// A macro finger that already cycled its slot this hold, so it does not fire on lift.
    cycled: bool,
}

/// A profile's starting board, model first, sketch second: the old twelve
/// slots, whose top row seeds the recent row and whose lower nine are the
/// customizable slots, so an upgrade loses nothing the board showed.
fn default_board(profile: usize) -> [u8; MAC_SLOTS] {
    if profile == 1 { [9, 10, 11, 5, 6, 2, 0, 1, 7, 8, 3, 12] } else { [0, 1, 2, 3, 5, 6, 7, 8, 12, 4, 9, 10] }
}

/// A profile's nine starting customizable slots (the board below the recent row).
fn default_slots(profile: usize) -> Vec<MacroSlot> {
    default_board(profile)[MAC_RECENT..].iter().map(|index| MacroSlot::Chord(*index)).collect()
}

/// A profile's starting recent row: the old board's top row, until commands
/// the user runs replace it one by one.
fn default_recent(profile: usize) -> Vec<MacroSlot> {
    default_board(profile)[..MAC_RECENT].iter().map(|index| MacroSlot::Chord(*index)).collect()
}

/// The touchpad's state between frames.
pub struct Touchpad {
    enabled: bool,
    /// Where the cursor is, in points; set once the screen's size is known.
    cursor: Option<Pos2>,
    /// The screen as last seen, for the islands' rects and clamping the cursor.
    screen: Option<Rect>,
    /// The fingers on the islands now, first first.
    fingers: Vec<Finger>,
    /// When the current pad gesture's first finger landed, and the most pad fingers it has had.
    gesture_start: f64,
    gesture_peak: usize,
    /// The furthest a lifted pad finger strayed in the current gesture.
    gesture_stray: f32,
    /// A primary press is held at the cursor (double-tap-drag or LEFT held).
    dragging: bool,
    /// LEFT is the finger holding that press.
    bal_held: bool,
    /// RIGHT is down but its press is not out yet: a tap right-clicks on lift, a slide
    /// right-drags, a still hold opens the pie, so the press waits for the gesture to say
    /// which it is.
    jobb_pending: bool,
    /// RIGHT holds a secondary press at the cursor (it slid into a right-drag).
    jobb_held: bool,
    /// The pie, while a long press (RIGHT's, or a finger's on the model) holds it open.
    pie: Option<Pie>,
    /// Sticky multi-select (the pie's MULTI slice): selection clicks carry SHIFT while
    /// it is on, pad on or off. Session-only, never a setting.
    multi: bool,
    /// The model's canvas rect and the toolbar's bottom edge, as the host last reported
    /// them: a canvas long press must land on the canvas below the toolbar, and the
    /// magnifier bubble stays below that edge. `None` canvas (the host has not said, or
    /// a dialog covers it) means no canvas pie.
    canvas: Option<Rect>,
    toolbar_bottom: f32,
    /// The magnifier's 1 cm circle in points: [`MAGNIFIER_CM`] at the host's
    /// points-per-centimetre, never tighter than the islands' [`HOLD_SLOP`].
    magnifier_slop: f32,
    /// How long a pad finger must stay inside that circle before the magnifier
    /// bubble appears, in seconds; Preferences adjusts it and it persists.
    magnifier_delay: f64,
    /// The magnifier's current settle circle (where the pad finger started it,
    /// when) and whether the bubble is up: pad touch only.
    magnifier_anchor: Option<(Pos2, f64)>,
    magnifier_shown: bool,
    /// Where the cursor was when the bubble came up: moving it more than
    /// [`Touchpad::magnifier_slop`] (10 mm) from there takes the bubble down
    /// until the finger settles again.
    magnifier_cursor: Option<Pos2>,
    /// A canvas finger's held-back events (its touch, the pointer move and press egui
    /// made of it, its moves), replayed untouched if the gesture turns out to be the
    /// app's, dropped if it becomes the pie. And whether that finger has lifted, so
    /// the frame's trailing release joins the replay.
    canvas_buffer: Vec<Event>,
    canvas_lifted: bool,
    /// Fingers down on the canvas outside the islands, the candidate included, so a
    /// second finger never also becomes a candidate.
    canvas_down: usize,
    /// Canvas pie fingers whose raw-stream lift the caller must turn into a cancel:
    /// their press reached the raw stream before the pie claimed them, so a plain
    /// removal would leave the navigation contact hanging.
    batch_cancels: Vec<u64>,
    /// The second tap is down and may become a drag once it slides.
    drag_armed: bool,
    /// A two-finger scroll is under way (its wheel Start is out).
    scrolling: bool,
    /// When the last tap on the pad lifted, for double-tap-drag.
    last_tap: Option<f64>,
    /// When the grip was last tapped, for the double-tap reset.
    last_grip_tap: Option<f64>,
    /// When the macro grip was last tapped, likewise.
    last_macro_grip_tap: Option<f64>,
    /// The macro island shows, its place once moved (a travel share like the button
    /// island's; `None` is above the button island), and its four slots as catalogue
    /// indices. All kept across toggles and restarts.
    macro_shown: bool,
    macro_frac: Option<Vec2>,
    /// The nine customizable macro slots per profile: model first, sketch
    /// second. The active profile follows the app's mode (a sketch being
    /// edited or not) while `profile_auto` is on.
    macros: [Vec<MacroSlot>; 2],
    /// Each profile's recent row, most recent first, at most [`MAC_RECENT`]:
    /// separate per profile, like the whole board. Kept across restarts.
    recents: [Vec<MacroSlot>; 2],
    profile: usize,
    profile_auto: bool,
    /// The macro board's dock: floating, or fixed to a side, opened by the MACRO chip. Kept
    /// across toggles and restarts, like whether the board shows.
    macro_dock: Dock,
    /// Where along its side a docked macro board sits, as a share of its travel:
    /// docked boards still slide up and down. Kept across restarts.
    macro_dock_y: f32,
    /// The macro grid shows all four rows instead of three. Kept across restarts.
    macro_expanded: bool,
    /// This grip drag just undocked the board: its lift must not redock it.
    just_undocked: bool,
    /// Macro and button islands are locked together (explicit Attach only, never
    /// by proximity): they move and dock as one, Flip swaps their sides.
    attached: bool,
    /// The button island sits on the macro board's right (true) or left.
    attach_right: bool,
    /// The islands' opacity, 0.2..=1 (Preferences slider). Kept across restarts.
    opacity: f32,
    /// Vibrations on or off (Preferences); kept across restarts.
    haptics_on: bool,
    /// The command picker, while open. Always starts closed.
    picker: Option<Picker>,
    /// Every app command the host supplied for the picker.
    commands: Vec<PickerCommand>,
    /// Commands a macro tap or the picker asked to run; the host drains these.
    run_queue: Vec<String>,
    /// The settings edge button was tapped; the host opens Preferences at
    /// Pen & Touch › Touchpad and drains this.
    open_settings: bool,
    /// The cursor magnifier bubble while a pad finger is down; kept across restarts.
    magnifier_on: bool,
    /// The last screenshot the magnifier asked for, landed by its callback, and the
    /// cropped texture drawn in the bubble. egui cannot sample the framebuffer, so the
    /// bubble shows a throttled screenshot crop — a frame or two behind the cursor.
    shot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    shot_texture: Option<egui::TextureHandle>,
    shot_requested: f64,
    shot_centre: Pos2,
    /// The laptop layout is on, and the share of the screen height above its hinge. Kept
    /// across toggles and restarts, like the pad's size.
    laptop: bool,
    split: f32,
    /// The pad finger's smoothed speed in points per second, for the acceleration curve,
    /// and when it last moved. Reset when a pad gesture starts.
    speed: f32,
    last_move: Option<f64>,
    /// Vibrations queued for the host, oldest first.
    haptics: Vec<Haptic>,
    /// Latched modifiers; they go off with the pad.
    ctrl: bool,
    shift: bool,
    /// The modifiers last sent as `Event::ModifiersChanged`, so unlatching sends the clearing
    /// event egui needs (its frame modifiers otherwise persist across frames).
    frame_mods: Modifiers,
    /// The pad island's size as a share of the screen; kept across toggles and restarts.
    pad_height: f32,
    pad_width: f32,
    /// The button island's place once moved, as a share of the distance it can travel (the
    /// screen minus the island's own size) on each axis: 0 is the left/top edge, 1 the
    /// right/bottom. A share, not points, so the island keeps its relative place when the
    /// screen's size in points changes — folding, rotating, or the interface scale — and a
    /// share in 0..=1 is on-screen by construction. `None` is beside the pad. Kept across
    /// toggles and restarts.
    btn_frac: Option<Vec2>,
    /// Cursor gain, and whether its slider is showing; both kept across toggles and restarts.
    gain: f32,
    sens_open: bool,
    /// The hint was closed with its ×; it stays closed across restarts.
    hint_dismissed: bool,
    /// The touch egui-winit is making pointer events of (the first one down), if any.
    pointer_touch: Option<TouchId>,
    /// That touch was the islands' and has lifted: drop its trailing pointer events.
    suppress_pointer: bool,
    /// Mouse events the toggle left for the next frame's input.
    pending: Vec<Event>,
    /// The island fingers seen in the last processed batch, by id, for the caller to drop from
    /// the raw pointer stream.
    batch: Vec<u64>,
}

impl Default for Touchpad {
    fn default() -> Self {
        Self {
            enabled: false,
            cursor: None,
            screen: None,
            fingers: Vec::new(),
            gesture_start: 0.0,
            gesture_peak: 0,
            gesture_stray: 0.0,
            dragging: false,
            bal_held: false,
            jobb_pending: false,
            jobb_held: false,
            pie: None,
            multi: false,
            canvas: None,
            toolbar_bottom: 0.0,
            magnifier_slop: MAGNIFIER_CM * POINTS_PER_CM,
            magnifier_delay: MAGNIFIER_DELAY,
            magnifier_anchor: None,
            magnifier_shown: false,
            magnifier_cursor: None,
            canvas_buffer: Vec::new(),
            canvas_lifted: false,
            canvas_down: 0,
            batch_cancels: Vec::new(),
            drag_armed: false,
            scrolling: false,
            last_tap: None,
            last_grip_tap: None,
            last_macro_grip_tap: None,
            macro_shown: true,
            macro_frac: None,
            macros: [default_slots(0), default_slots(1)],
            recents: [default_recent(0), default_recent(1)],
            profile: 0,
            profile_auto: true,
            macro_dock: Dock::Floating,
            macro_dock_y: 1.0,
            macro_expanded: false,
            just_undocked: false,
            attached: false,
            attach_right: true,
            opacity: 1.0,
            haptics_on: true,
            picker: None,
            commands: Vec::new(),
            run_queue: Vec::new(),
            open_settings: false,
            magnifier_on: true,
            shot: Arc::new(Mutex::new(None)),
            shot_texture: None,
            shot_requested: f64::NEG_INFINITY,
            shot_centre: Pos2::ZERO,
            laptop: false,
            split: SPLIT,
            speed: 0.0,
            last_move: None,
            haptics: Vec::new(),
            ctrl: false,
            shift: false,
            frame_mods: Modifiers::NONE,
            pad_height: PAD_HEIGHT,
            pad_width: PAD_WIDTH,
            btn_frac: None,
            gain: DEFAULT_GAIN,
            sens_open: false,
            hint_dismissed: false,
            pointer_touch: None,
            suppress_pointer: false,
            pending: Vec::new(),
            batch: Vec::new(),
        }
    }
}

impl Touchpad {
    /// The settings as one short string for eframe storage, versioned: v4 splits
    /// each profile's board into its nine customizable slots (`macros`/`macrosk`)
    /// and its recent row (`recent`/`recentk`), `c<index>` chords, `cmd:<id>`
    /// commands or `empty`, `+`-joined. v3 and older still read: their twelve
    /// slots split the same way, the top row seeding the recent row, so nothing
    /// the old board showed is lost. Fields an older build never wrote keep
    /// their defaults.
    pub fn settings(&self) -> String {
        let share = |frac: Option<Vec2>| match frac {
            Some(frac) => format!("{:.6},{:.6}", clamped_or(frac.x, (0.0, 1.0), 0.0), clamped_or(frac.y, (0.0, 1.0), 0.0)),
            None => "-".to_string(),
        };
        let slots = |profile: usize| self.macros[profile].iter().map(MacroSlot::encode).collect::<Vec<_>>().join("+");
        let recent = |profile: usize| self.recents[profile].iter().map(MacroSlot::encode).collect::<Vec<_>>().join("+");
        format!(
            "v4;ph={:.6};pw={:.6};gain={:.6};sens={};hint={};btn={};mac={};macfrac={};macros={};lap={};split={:.6};dock={};hap={};macrosk={};prof={};profauto={};mag={};magdelay={:.6};opacity={:.6};attach={};attachr={};docky={:.6};macexp={};recent={};recentk={}",
            clamped_or(self.pad_height, PAD_HEIGHT_RANGE, PAD_HEIGHT),
            clamped_or(self.pad_width, PAD_WIDTH_RANGE, PAD_WIDTH),
            clamped_or(self.gain, GAIN_RANGE, DEFAULT_GAIN),
            u8::from(self.sens_open),
            u8::from(self.hint_dismissed),
            share(self.btn_frac),
            u8::from(self.macro_shown),
            share(self.macro_frac),
            slots(0),
            u8::from(self.laptop),
            clamped_or(self.split, SPLIT_RANGE, SPLIT),
            match self.macro_dock {
                Dock::Floating => 0,
                Dock::Left => 1,
                Dock::Right => 2,
            },
            u8::from(self.haptics_on),
            slots(1),
            self.profile,
            u8::from(self.profile_auto),
            u8::from(self.magnifier_on),
            clamped_or(self.magnifier_delay as f32, MAGNIFIER_DELAY_RANGE, MAGNIFIER_DELAY as f32),
            clamped_or(self.opacity, OPACITY_RANGE, 1.0),
            u8::from(self.attached),
            u8::from(self.attach_right),
            clamped_or(self.macro_dock_y, (0.0, 1.0), 1.0),
            u8::from(self.macro_expanded),
            recent(0),
            recent(1),
        )
    }

    /// Read back what [`Touchpad::settings`] wrote (v1/v2 strings read too). The
    /// stored string is hostile until proven otherwise, so every field falls back
    /// to its default on its own, every number is clamped, and nothing can panic.
    pub fn restore_settings(&mut self, stored: &str) {
        let (mut pad_height, mut pad_width, mut gain) = (PAD_HEIGHT, PAD_WIDTH, DEFAULT_GAIN);
        let (mut sens_open, mut hint_dismissed, mut btn_frac) = (false, false, None);
        let (mut macro_shown, mut macro_frac) = (true, None);
        let mut macros = [default_slots(0), default_slots(1)];
        let mut recents = [default_recent(0), default_recent(1)];
        let (mut profile, mut profile_auto) = (0usize, true);
        let mut magnifier_on = true;
        let (mut laptop, mut split) = (false, SPLIT);
        let (mut macro_dock, mut haptics_on) = (Dock::Floating, true);
        let mut magnifier_delay = MAGNIFIER_DELAY;
        let (mut opacity, mut attached, mut attach_right) = (1.0f32, false, true);
        let (mut macro_dock_y, mut macro_expanded) = (1.0f32, false);
        if stored.len() <= 2048 {
            let mut fields = stored.split(';');
            let version = fields.next().map(|version| version.trim().to_string());
            if version.as_deref().is_some_and(|version| matches!(version, "v1" | "v2" | "v3" | "v4")) {
                let legacy_board = version.as_deref() != Some("v4");
                for field in fields {
                    let Some((key, value)) = field.split_once('=') else { continue };
                    match key.trim() {
                        "ph" => pad_height = parsed(value, PAD_HEIGHT_RANGE).unwrap_or(pad_height),
                        "pw" => pad_width = parsed(value, PAD_WIDTH_RANGE).unwrap_or(pad_width),
                        "gain" => gain = parsed(value, GAIN_RANGE).unwrap_or(gain),
                        "sens" => sens_open = parsed_flag(value).unwrap_or(sens_open),
                        "hint" => hint_dismissed = parsed_flag(value).unwrap_or(hint_dismissed),
                        "btn" => btn_frac = parsed_btn(value).unwrap_or(btn_frac),
                        "mac" => macro_shown = parsed_flag(value).unwrap_or(macro_shown),
                        "macfrac" => macro_frac = parsed_btn(value).unwrap_or(macro_frac),
                        "macros" => {
                            if legacy_board {
                                (recents[0], macros[0]) = split_board(value, 0);
                            } else {
                                macros[0] = parsed_slots(value, default_slots(0));
                            }
                        }
                        "recent" => recents[0] = parsed_recent(value, 0),
                        "recentk" => recents[1] = parsed_recent(value, 1),
                        "macrosk" => {
                            if legacy_board {
                                (recents[1], macros[1]) = split_board(value, 1);
                            } else {
                                macros[1] = parsed_slots(value, default_slots(1));
                            }
                        }
                        "prof" => profile = if value.trim() == "1" { 1 } else { 0 },
                        "profauto" => profile_auto = parsed_flag(value).unwrap_or(profile_auto),
                        "mag" => magnifier_on = parsed_flag(value).unwrap_or(magnifier_on),
                        "lap" => laptop = parsed_flag(value).unwrap_or(laptop),
                        "split" => split = parsed(value, SPLIT_RANGE).unwrap_or(split),
                        "dock" => {
                            macro_dock = match value.trim() {
                                "1" => Dock::Left,
                                "2" => Dock::Right,
                                "0" => Dock::Floating,
                                _ => macro_dock,
                            }
                        }
                        "hap" => haptics_on = parsed_flag(value).unwrap_or(haptics_on),
                        "magdelay" | "hold" => magnifier_delay = f64::from(parsed(value, MAGNIFIER_DELAY_RANGE).unwrap_or(magnifier_delay as f32)),
                        "opacity" => opacity = parsed(value, OPACITY_RANGE).unwrap_or(opacity),
                        "attach" => attached = parsed_flag(value).unwrap_or(attached),
                        "attachr" => attach_right = parsed_flag(value).unwrap_or(attach_right),
                        "docky" => macro_dock_y = parsed(value, (0.0, 1.0)).unwrap_or(macro_dock_y),
                        "macexp" => macro_expanded = parsed_flag(value).unwrap_or(macro_expanded),
                        _ => {}
                    }
                }
            }
        }
        self.pad_height = pad_height;
        self.pad_width = pad_width;
        self.gain = gain;
        self.sens_open = sens_open;
        self.hint_dismissed = hint_dismissed;
        self.btn_frac = btn_frac;
        self.macro_shown = macro_shown;
        self.macro_frac = macro_frac;
        self.macros = macros;
        self.recents = recents;
        self.profile = profile;
        self.profile_auto = profile_auto;
        self.magnifier_on = magnifier_on;
        self.laptop = laptop;
        self.split = split;
        self.macro_dock = macro_dock;
        self.haptics_on = haptics_on;
        self.magnifier_delay = magnifier_delay;
        self.opacity = opacity;
        self.attached = attached;
        self.attach_right = attach_right;
        self.macro_dock_y = macro_dock_y;
        self.macro_expanded = macro_expanded;
    }

    /// The hinge's y in the laptop layout: the model above it, the islands below.
    fn hinge(&self, screen: Rect) -> f32 {
        screen.top() + screen.height() * clamped_or(self.split, SPLIT_RANGE, SPLIT)
    }

    /// The pad island's rect: anchored bottom-right with an edge gap, its width capped so the
    /// button island still fits beside it with gaps. In the laptop layout it fills the
    /// bottom half between the button and macro columns, under the hinge.
    fn pad(&self, screen: Rect) -> Rect {
        if self.laptop {
            let left = screen.left() + EDGE + BTN_W + GAP;
            let right = (screen.right() - EDGE - MAC_W - GAP).max(left + 120.0);
            let top = self.hinge(screen) + GAP;
            return Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, screen.bottom() - EDGE));
        }
        let cap = (screen.width() - EDGE * 2.0 - GAP - BTN_W).max(120.0);
        let w = (screen.width() * self.pad_width).min(cap);
        let h = screen.height() * self.pad_height;
        Rect::from_min_size(egui::pos2(screen.right() - EDGE - w, screen.bottom() - EDGE - h), Vec2::new(w, h))
    }

    /// The button island's size.
    fn btn_size() -> Vec2 {
        Vec2::new(BTN_W, BTN_PAD * 2.0 + GRIP_H + MOUSE_H * 2.0 + SEP_H + MOD_H * 2.0 + BTN_GAP * 5.0)
    }

    /// The button island's rect: where it was left, or beside the pad, bottom-aligned; in
    /// the laptop layout the bottom half's left column. Either way it is clamped fully
    /// on-screen, so a fold, a rotation or an interface-scale change that shrinks the screen
    /// in points can never strand it half off the edge. (On a screen smaller than the island
    /// itself it pins to the top-left; nothing can fit it then.)
    fn btn_island(&self, screen: Rect) -> Rect {
        let size = Self::btn_size();
        if self.laptop {
            return Rect::from_min_size(egui::pos2(screen.left() + EDGE, screen.bottom() - EDGE - size.y), size);
        }
        let pad = self.pad(screen);
        let home = egui::pos2((pad.left() - GAP - size.x).max(screen.left() + EDGE), screen.bottom() - EDGE - size.y);
        let at = self.btn_frac.map_or(home, |frac| island_at(frac, screen, size));
        Rect::from_min_size(at.clamp(screen.min, (screen.max - size).max(screen.min)), size)
    }

    /// The macro island's size: compact, three rows of slots showing (four expanded).
    fn macro_size(&self) -> Vec2 {
        let rows = if self.macro_expanded { 4.0 } else { 3.0 };
        Vec2::new(MAC_W, BTN_PAD * 2.0 + MAC_HEADER + rows * MAC_H + (rows + 1.0) * BTN_GAP + MAC_FOOTER)
    }

    /// The macro island's rect: where it was left, docked to a side at its stored
    /// height (docked boards still slide up and down), or above the button island's
    /// home. In the laptop layout the bottom half's right column. Clamped on-screen.
    fn macro_island(&self, screen: Rect) -> Rect {
        let size = self.macro_size();
        if self.laptop {
            return Rect::from_min_size(egui::pos2(screen.right() - EDGE - size.x, screen.bottom() - EDGE - size.y), size);
        }
        match self.macro_dock {
            Dock::Left | Dock::Right => {
                let x = if self.macro_dock == Dock::Left { screen.left() + EDGE } else { screen.right() - EDGE - size.x };
                let travel = (screen.height() - EDGE * 2.0 - size.y).max(0.0);
                let y = screen.top() + EDGE + clamped_or(self.macro_dock_y, (0.0, 1.0), 1.0) * travel;
                return Rect::from_min_size(egui::pos2(x, y), size);
            }
            Dock::Floating => {}
        }
        let pad = self.pad(screen);
        let btn_home = egui::pos2((pad.left() - GAP - BTN_W).max(screen.left() + EDGE), screen.bottom() - EDGE - Self::btn_size().y);
        let home = egui::pos2((btn_home.x - (MAC_W - BTN_W)).max(screen.left() + EDGE), btn_home.y - GAP - size.y);
        let at = self.macro_frac.map_or(home, |frac| island_at(frac, screen, size));
        Rect::from_min_size(at.clamp(screen.min, (screen.max - size).max(screen.min)), size)
    }

    /// The macro island's cells: header grip, expand and close, the visible slots,
    /// and the footer (Commands / Flip / Attach).
    fn macro_cells(&self, island: Rect) -> Vec<(Role, Rect)> {
        let mut cells = Vec::new();
        let inner = island.shrink(BTN_PAD);
        let header = Rect::from_min_size(inner.min, Vec2::new(inner.width(), MAC_HEADER));
        cells.push((Role::MacroGrip, Rect::from_min_size(header.min, Vec2::new(header.width() - 76.0, MAC_HEADER))));
        cells.push((Role::MacroExpand, Rect::from_min_size(egui::pos2(header.right() - 76.0, header.top()), Vec2::new(38.0, MAC_HEADER))));
        cells.push((Role::MacroClose, Rect::from_min_size(egui::pos2(header.right() - 38.0, header.top()), Vec2::new(38.0, MAC_HEADER))));
        let rows = if self.macro_expanded { 4 } else { 3 };
        let cell_w = (inner.width() - BTN_GAP * (MAC_COLS - 1) as f32) / MAC_COLS as f32;
        for index in 0..rows * MAC_COLS {
            let col = (index % MAC_COLS) as f32;
            let row = (index / MAC_COLS) as f32;
            let at = egui::pos2(inner.left() + col * (cell_w + BTN_GAP), inner.top() + MAC_HEADER + BTN_GAP + row * (MAC_H + BTN_GAP));
            cells.push((Role::Macro(index as u8), Rect::from_min_size(at, Vec2::new(cell_w, MAC_H))));
        }
        let footer_y = island.bottom() - BTN_PAD - MAC_FOOTER;
        let foot_w = (inner.width() - BTN_GAP * 2.0) / 3.0;
        for (n, role) in [Role::MacroCmds, Role::MacroFlip, Role::MacroAttach].into_iter().enumerate() {
            let at = egui::pos2(inner.left() + n as f32 * (foot_w + BTN_GAP), footer_y);
            cells.push((role, Rect::from_min_size(at, Vec2::new(foot_w, MAC_FOOTER))));
        }
        cells
    }

    /// A slot's label: the chord's name, or the command's label (its id's tail
    /// when the host has not supplied the catalogue).
    fn slot_label(&self, slot: &MacroSlot) -> String {
        match slot {
            MacroSlot::Empty => "\u{2014}".to_string(),
            MacroSlot::Chord(index) => macro_def(*index).0.to_string(),
            MacroSlot::Command(id) => self
                .commands
                .iter()
                .find(|command| &command.id == id)
                .map(|command| command.label.clone())
                .unwrap_or_else(|| id.rsplit('.').next().unwrap_or(id).replace('_', " ")),
        }
    }

    /// What board cell `index` (0..12, row by row) holds in the active
    /// profile: the top row is the recent row, the nine below customizable.
    fn board_slot(&self, index: usize) -> Option<MacroSlot> {
        if index < MAC_RECENT { self.recents[self.profile].get(index).cloned() } else { self.macros[self.profile].get(index - MAC_RECENT).cloned() }
    }

    /// A command ran in the active profile: it goes to the front of that
    /// profile's recent row (no duplicates, at most three). The other
    /// profile's row is untouched — separate, like the whole board.
    fn note_recent(&mut self, slot: MacroSlot) {
        if slot == MacroSlot::Empty {
            return;
        }
        let recent = &mut self.recents[self.profile];
        recent.retain(|entry| entry != &slot);
        recent.insert(0, slot);
        recent.truncate(MAC_RECENT);
    }

    /// The host saw an app command start outside the board (the toolbar, the
    /// search box): it joins the active profile's recent row.
    pub fn note_recent_command(&mut self, id: &str) {
        if !id.is_empty() && id.len() <= 80 {
            self.note_recent(MacroSlot::Command(id.to_string()));
        }
    }

    /// The Macro toolbar section of Preferences: each profile's recent row
    /// (locked) and nine customizable slots, as labels, model first.
    pub fn macro_labels(&self) -> [(Vec<String>, Vec<String>); 2] {
        [0, 1].map(|profile| {
            (
                self.recents[profile].iter().map(|slot| self.slot_label(slot)).collect(),
                self.macros[profile].iter().map(|slot| self.slot_label(slot)).collect(),
            )
        })
    }

    /// Every assignable entry for Preferences' picker: the chord catalogue,
    /// then every host command, as (encoded slot, label, group).
    pub fn macro_catalogue(&self) -> Vec<(String, String, String)> {
        let mut entries: Vec<(String, String, String)> =
            (0..MACRO_COUNT).map(|index| (MacroSlot::Chord(index).encode(), macro_def(index).0.to_string(), "Keys".to_string())).collect();
        entries.extend(
            self.commands.iter().map(|command| (MacroSlot::Command(command.id.clone()).encode(), command.label.clone(), command.group.clone())),
        );
        entries
    }

    /// Preferences assigned (or cleared, with `empty`) one customizable slot.
    /// Out-of-range or unreadable values change nothing.
    pub fn set_macro_slot(&mut self, profile: usize, slot: usize, encoded: &str) {
        if slot < MAC_CUSTOM
            && let Some(parsed) = MacroSlot::decode(encoded)
            && let Some(target) = self.macros.get_mut(profile).and_then(|slots| slots.get_mut(slot))
        {
            *target = parsed;
        }
    }

    /// Preferences reset one profile's nine customizable slots to their
    /// defaults; its recent row is the user's history and stays.
    pub fn reset_macros(&mut self, profile: usize) {
        if profile < 2 {
            self.macros[profile] = default_slots(profile);
        }
    }

    /// The button island's rows: grip, LEFT, RIGHT, CTRL, SHIFT.
    fn btn_rows(island: Rect) -> [(Role, Rect); 5] {
        let x = island.left() + BTN_PAD;
        let w = island.width() - BTN_PAD * 2.0;
        let rows = [(Role::Grip, GRIP_H), (Role::Bal, MOUSE_H), (Role::Jobb, MOUSE_H), (Role::Ctrl, MOD_H), (Role::Shift, MOD_H)];
        let mut y = island.top() + BTN_PAD;
        rows.map(|(role, h)| {
            if role == Role::Ctrl {
                y += SEP_H;
            }
            let rect = Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, h));
            y += h + BTN_GAP;
            (role, rect)
        })
    }

    /// The toggle's rect: above the pad's top-right corner, in the same place on or off.
    fn toggle_rect(&self, screen: Rect) -> Rect {
        let pad = self.pad(screen);
        let y = (pad.top() - TOGGLE.y - 8.0).max(screen.top() + EDGE);
        Rect::from_min_size(egui::pos2(screen.right() - EDGE - TOGGLE.x, y), TOGGLE)
    }

    /// The sensitivity chip's rect: above the pad's top-left corner.
    fn chip_rect(&self, screen: Rect) -> Rect {
        let pad = self.pad(screen);
        let y = (pad.top() - CHIP.y - 8.0).max(screen.top() + EDGE);
        Rect::from_min_size(egui::pos2(pad.left(), y), CHIP)
    }

    /// The MACRO chip's rect, right of the sensitivity chip; tapping it opens or closes
    /// the macro board, floating or docked.
    fn macro_chip_rect(&self, screen: Rect) -> Rect {
        let chip = self.chip_rect(screen);
        Rect::from_min_size(egui::pos2(chip.right() + 8.0, chip.top()), CHIP)
    }

    /// The LAPTOP chip's rect, left of the PAD toggle.
    fn laptop_chip_rect(&self, screen: Rect) -> Rect {
        let toggle = self.toggle_rect(screen);
        let w = 92.0;
        Rect::from_min_size(egui::pos2((toggle.left() - 8.0 - w).max(screen.left() + EDGE), toggle.bottom() - CHIP.y), Vec2::new(w, CHIP.y))
    }

    /// The settings button on the pad's right edge: opens Preferences at the
    /// Touchpad section. No separate mod menu.
    fn settings_edge_rect(&self, screen: Rect) -> Rect {
        let pad = self.pad(screen);
        Rect::from_center_size(egui::pos2(pad.right(), pad.center().y), Vec2::new(44.0, 64.0))
    }

    /// The command picker's panel, centred.
    fn picker_panel(&self, screen: Rect) -> Rect {
        let size = Vec2::new(560.0_f32.min(screen.width() - EDGE * 2.0), 620.0_f32.min(screen.height() - EDGE * 2.0));
        Rect::from_center_size(screen.center(), size)
    }

    /// The picker's entries under the current filter: the chord catalogue first,
    /// then every host command whose label, id or group matches. Each entry is
    /// what picking it assigns (or runs, in run mode) and its label.
    fn picker_entries(&self) -> Vec<(MacroSlot, String, String)> {
        let filter = self.picker.as_ref().map_or("", |picker| picker.filter.as_str()).to_lowercase();
        let matches = |text: &str| filter.is_empty() || text.to_lowercase().contains(&filter);
        let mut entries = Vec::new();
        for index in 0..MACRO_COUNT {
            let label = macro_def(index).0;
            if matches(label) || matches("keys") {
                entries.push((MacroSlot::Chord(index), label.to_string(), "Keys".to_string()));
            }
        }
        for command in &self.commands {
            if matches(&command.label) || matches(&command.id) || matches(&command.group) {
                entries.push((MacroSlot::Command(command.id.clone()), command.label.clone(), command.group.clone()));
            }
        }
        entries
    }

    /// The picker's visible rows: index into `picker_entries` and rect, scrolled
    /// by whole rows and clamped to the list.
    fn picker_rows(&self, screen: Rect) -> Vec<(u16, Rect)> {
        let panel = self.picker_panel(screen);
        let list_top = panel.top() + 108.0;
        let row_h = 44.0;
        let visible = ((panel.bottom() - 12.0 - list_top) / row_h).floor().max(0.0) as usize;
        let total = self.picker_entries().len();
        let scroll = self.picker.as_ref().map_or(0.0, |picker| picker.scroll);
        let first = (scroll.max(0.0) as usize).min(total.saturating_sub(visible.max(1)));
        (0..visible)
            .filter_map(|n| {
                let index = first + n;
                (index < total).then(|| {
                    (
                        index as u16,
                        Rect::from_min_size(
                            egui::pos2(panel.left() + 16.0, list_top + n as f32 * row_h),
                            Vec2::new(panel.width() - 32.0, row_h - 4.0),
                        ),
                    )
                })
            })
            .collect()
    }

    /// A locked pair's move, clamped so neither island leaves the screen.
    fn clamp_pair_delta(&self, screen: Rect, delta: Vec2) -> Vec2 {
        let pair = self.macro_island(screen).union(self.btn_island(screen));
        Vec2::new(
            delta.x.clamp(screen.left() + 4.0 - pair.left(), screen.right() - 4.0 - pair.right()),
            delta.y.clamp(screen.top() + 4.0 - pair.top(), screen.bottom() - 4.0 - pair.bottom()),
        )
    }

    /// Islands never overlap: a desired top-left is resolved axis by axis from
    /// where the island is, stopping at the pad's and the other island's edges
    /// (with the gap), so buttons beside the pad cannot slide into each other.
    fn resolve_move(&self, screen: Rect, size: Vec2, from: Pos2, desired: Pos2, obstacles: &[Rect]) -> Pos2 {
        let clamp_screen =
            |at: Pos2| at.clamp(screen.min + Vec2::splat(4.0), (screen.max - size - Vec2::splat(4.0)).max(screen.min + Vec2::splat(4.0)));
        let hits = |at: Pos2| {
            let rect = Rect::from_min_size(at, size).expand(GAP / 2.0);
            obstacles.iter().any(|obstacle| rect.intersects(obstacle.expand(GAP / 2.0)))
        };
        let mut at = clamp_screen(from);
        let step_x = clamp_screen(egui::pos2(desired.x, at.y));
        if !hits(step_x) {
            at = step_x;
        }
        let step_y = clamp_screen(egui::pos2(at.x, desired.y));
        if !hits(step_y) {
            at = step_y;
        }
        at
    }

    /// Snap the attached pair together: the button island beside the macro board
    /// on the chosen side, tops aligned, the pair kept on-screen and off the pad.
    fn snap_attached(&mut self, screen: Rect) {
        if !self.attached || self.laptop {
            return;
        }
        let macro_rect = self.macro_island(screen);
        let btn_size = Self::btn_size();
        let pair_w = MAC_W + GAP + BTN_W;
        let mut macro_at = macro_rect.min;
        macro_at.x = macro_at.x.clamp(screen.left() + 4.0, (screen.right() - 4.0 - pair_w).max(screen.left() + 4.0));
        macro_at.y = macro_at.y.clamp(screen.top() + 4.0, (screen.bottom() - 4.0 - macro_rect.height().max(btn_size.y)).max(screen.top() + 4.0));
        let btn_at = if self.attach_right { egui::pos2(macro_at.x + MAC_W + GAP, macro_at.y) } else { egui::pos2(macro_at.x, macro_at.y) };
        let macro_at = if self.attach_right { macro_at } else { egui::pos2(macro_at.x + BTN_W + GAP, macro_at.y) };
        // Off the pad: shift the pair up until it clears, if it can.
        let pad = self.pad(screen);
        let pair = Rect::from_min_size(egui::pos2(macro_at.x.min(btn_at.x), macro_at.y), Vec2::new(pair_w, macro_rect.height().max(btn_size.y)));
        let lift = if pair.intersects(pad.expand(GAP / 2.0)) { (pair.bottom() - pad.top() + GAP).max(0.0) } else { 0.0 };
        let macro_at = egui::pos2(macro_at.x, (macro_at.y - lift).max(screen.top() + 4.0));
        let btn_at = egui::pos2(btn_at.x, (btn_at.y - lift).max(screen.top() + 4.0));
        self.macro_dock = Dock::Floating;
        self.macro_frac = Some(island_frac_of(macro_at, screen, self.macro_size()));
        self.btn_frac = Some(island_frac_of(btn_at, screen, btn_size));
    }

    /// Attach locks macro and buttons together; Detach frees them. Proximity
    /// alone never attaches — only this button (or Flip) does.
    fn toggle_attach(&mut self, screen: Rect) {
        self.attached = !self.attached;
        if self.attached {
            let macro_rect = self.macro_island(screen);
            let btn_rect = self.btn_island(screen);
            self.attach_right = btn_rect.center().x >= macro_rect.center().x;
            self.snap_attached(screen);
        }
        self.haptics.push(Haptic::Snap);
    }

    /// Flip swaps the pair's sides, attaching first if they were separate.
    fn flip_attached(&mut self, screen: Rect) {
        self.attach_right = !self.attach_right;
        self.attached = true;
        self.snap_attached(screen);
        self.haptics.push(Haptic::Snap);
    }

    /// The MACRO chip tapped: open or close the macro board, wherever it lives — the
    /// floating island, or docked fixed to the side chosen in Preferences.
    fn toggle_macro_board(&mut self) {
        self.macro_shown = !self.macro_shown;
        self.haptics.push(Haptic::Snap);
    }

    /// The sensitivity panel and its slider track, above the chip.
    fn sens_panel(&self, screen: Rect) -> (Rect, Rect) {
        let chip = self.chip_rect(screen);
        let w = 260.0_f32.min(screen.width() - EDGE * 2.0);
        let x = chip.left().min(screen.right() - EDGE - w).max(screen.left() + EDGE);
        let y = (chip.top() - 72.0).max(screen.top() + EDGE);
        let panel = Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, 64.0));
        let track =
            Rect::from_min_max(egui::pos2(panel.left() + 16.0, panel.bottom() - 26.0), egui::pos2(panel.right() - 16.0, panel.bottom() - 10.0));
        (panel, track)
    }

    /// The hint's × zone: the pad island's top-right corner.
    fn hint_close(&self, screen: Rect) -> Rect {
        let pad = self.pad(screen);
        Rect::from_min_size(egui::pos2(pad.right() - 44.0, pad.top()), Vec2::new(44.0, 38.0))
    }

    /// The resize handles' zones, straddling the pad's top and left edges.
    fn resize_zones(&self, screen: Rect) -> [(Role, Rect); 2] {
        let pad = self.pad(screen);
        // In the laptop layout the top handle moves the hinge split and there is no width
        // handle: the pad already fills the bottom half between the columns.
        let width = if self.laptop { Rect::NOTHING } else { Rect::from_center_size(egui::pos2(pad.left(), pad.center().y), Vec2::new(30.0, 110.0)) };
        [(Role::ResizeHeight, Rect::from_center_size(egui::pos2(pad.center().x, pad.top()), Vec2::new(110.0, 30.0))), (Role::ResizeWidth, width)]
    }

    /// Which island part a touch at `pos` lands on, if any.
    fn role_at(&self, screen: Rect, pos: Pos2) -> Option<Role> {
        if self.toggle_rect(screen).contains(pos) {
            return Some(Role::Toggle);
        }
        if !self.enabled {
            return None;
        }
        if self.picker.is_some() {
            // The picker is modal: a row picks, a drag on the list scrolls, the
            // × or anywhere outside closes.
            let panel = self.picker_panel(screen);
            if panel.contains(pos) {
                if Rect::from_min_size(egui::pos2(panel.right() - 52.0, panel.top()), Vec2::new(52.0, 52.0)).contains(pos) {
                    return Some(Role::PickerClose);
                }
                for (index, rect) in self.picker_rows(screen) {
                    if rect.contains(pos) {
                        return Some(Role::PickerItem(index));
                    }
                }
                return Some(Role::PickerList);
            }
            return Some(Role::PickerClose);
        }
        if self.sens_open {
            let (panel, _) = self.sens_panel(screen);
            if panel.contains(pos) {
                return Some(Role::SensSlider);
            }
        }
        if self.chip_rect(screen).contains(pos) {
            return Some(Role::SensChip);
        }
        if self.laptop_chip_rect(screen).contains(pos) {
            return Some(Role::LaptopChip);
        }
        if self.settings_edge_rect(screen).contains(pos) {
            return Some(Role::SettingsEdge);
        }
        if self.macro_chip_rect(screen).contains(pos) {
            return Some(Role::MacroChip);
        }
        for (role, rect) in self.resize_zones(screen) {
            if rect.contains(pos) {
                return Some(role);
            }
        }
        if !self.hint_dismissed && self.hint_close(screen).contains(pos) {
            return Some(Role::HintClose);
        }
        if self.macro_shown {
            let island = self.macro_island(screen);
            if island.contains(pos) {
                for (role, rect) in self.macro_cells(island) {
                    if rect.contains(pos) {
                        return Some(role);
                    }
                }
                return Some(Role::MacroGrip);
            }
        }
        let island = self.btn_island(screen);
        if island.contains(pos) {
            for (role, rect) in Self::btn_rows(island) {
                if rect.contains(pos) {
                    return Some(role);
                }
            }
            return Some(Role::Grip);
        }
        if self.pad(screen).contains(pos) {
            return Some(Role::Pad);
        }
        None
    }

    /// The latched modifiers; [`Touchpad::process`] sends them as `Event::ModifiersChanged`
    /// (egui 0.37's `RawInput` has no modifiers field to set) and they ride on every
    /// synthesized button and wheel event.
    pub fn modifiers(&self) -> Modifiers {
        // MULTI's SHIFT rides along pad on or off — replacing the buttons is its point —
        // while the island latches still go off with the pad.
        let (ctrl, shift) = if self.enabled { (self.ctrl, self.shift) } else { (false, false) };
        Modifiers { ctrl, command: ctrl, shift: shift || self.multi, ..Modifiers::NONE }
    }

    /// The host reports the model's canvas rect and the toolbar's bottom edge each
    /// frame: a long press on the canvas below the toolbar opens the pie there, and
    /// the magnifier bubble never rises over the toolbar. A `None` canvas (a dialog
    /// or page covers the model) disables the canvas pie for now.
    pub fn set_canvas(&mut self, canvas: Option<Rect>, toolbar_bottom: f32, points_per_cm: f32) {
        self.canvas = canvas.filter(|rect| rect.is_positive() && rect.is_finite());
        self.toolbar_bottom = if toolbar_bottom.is_finite() { toolbar_bottom.max(0.0) } else { 0.0 };
        // Hostile or unknown density falls back to the unzoomed 63 points/cm; the
        // circle is clamped so a bogus value can neither strangle it nor make the
        // magnifier appear on any slide.
        let ppc = if points_per_cm.is_finite() && points_per_cm > 0.0 { points_per_cm } else { POINTS_PER_CM };
        self.magnifier_slop = (MAGNIFIER_CM * ppc).clamp(HOLD_SLOP, 240.0);
    }

    /// Turn the pad on or off. Turning it off mid-drag lets the presses go first and unlatches
    /// the modifiers; turning it on puts the pointer at the cursor, so the pick under it
    /// highlights at once.
    pub fn set_enabled(&mut self, on: bool) {
        if self.enabled == on {
            return;
        }
        self.enabled = on;
        if on {
            if let Some(cursor) = self.cursor {
                self.pending.push(Event::PointerMoved(cursor));
            }
        } else {
            if let Some(cursor) = self.cursor {
                if self.dragging {
                    self.pending.push(button(cursor, PointerButton::Primary, false, self.modifiers()));
                }
                if self.jobb_held {
                    self.pending.push(button(cursor, PointerButton::Secondary, false, self.modifiers()));
                }
            }
            self.picker = None;
            self.magnifier_anchor = None;
            self.magnifier_shown = false;
            self.magnifier_cursor = None;
            self.dragging = false;
            self.bal_held = false;
            self.jobb_pending = false;
            self.jobb_held = false;
            // A pie held open by a finger on the model survives the pad going off — it
            // is the buttons' replacement, not the islands'. MULTI survives too.
            if !self.fingers.iter().any(|f| f.role == Role::Canvas) {
                self.pie = None;
            }
            self.ctrl = false;
            self.shift = false;
            self.fingers.retain(|f| f.role == Role::Canvas);
            self.drag_armed = false;
            self.scrolling = false;
            self.pending.push(Event::PointerGone);
        }
    }

    /// The island fingers in the last batch [`Touchpad::process`] saw, by touch id.
    pub fn batch_fingers(&self) -> &[u64] {
        &self.batch
    }

    /// Canvas pie fingers lifting in the last batch: the caller turns their raw-stream
    /// lift into a cancel instead of dropping it (their press reached that stream).
    pub fn batch_cancels(&self) -> &[u64] {
        &self.batch_cancels
    }

    /// The vibrations queued since the last call, oldest first, for the host to play.
    /// With haptics switched off in Preferences the queue is dropped instead.
    pub fn take_haptics(&mut self) -> Vec<Haptic> {
        let queued = std::mem::take(&mut self.haptics);
        if self.haptics_on { queued } else { Vec::new() }
    }

    /// The host supplies every app command for the picker, once at startup.
    pub fn set_commands(&mut self, commands: Vec<PickerCommand>) {
        self.commands = commands;
    }

    /// Commands macro taps and the picker asked to run, oldest first.
    pub fn take_commands(&mut self) -> Vec<String> {
        std::mem::take(&mut self.run_queue)
    }

    /// Whether the settings edge button asked for Preferences (at the
    /// Touchpad section) since the host last asked.
    pub fn take_open_settings(&mut self) -> bool {
        std::mem::take(&mut self.open_settings)
    }

    // Preferences sync: the Pen & Touch page edits these through the host.
    pub fn opacity(&self) -> f32 {
        self.opacity
    }
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = clamped_or(opacity, OPACITY_RANGE, 1.0);
    }
    pub fn gain(&self) -> f32 {
        self.gain
    }
    pub fn set_gain(&mut self, gain: f32) {
        self.gain = clamped_or(gain, GAIN_RANGE, DEFAULT_GAIN);
    }
    pub fn magnifier_on(&self) -> bool {
        self.magnifier_on
    }
    pub fn set_magnifier_on(&mut self, on: bool) {
        self.magnifier_on = on;
    }
    pub fn magnifier_delay(&self) -> f32 {
        self.magnifier_delay as f32
    }
    pub fn set_magnifier_delay(&mut self, delay: f32) {
        self.magnifier_delay = f64::from(clamped_or(delay, MAGNIFIER_DELAY_RANGE, MAGNIFIER_DELAY as f32));
    }
    pub fn haptics_on(&self) -> bool {
        self.haptics_on
    }
    pub fn set_haptics_on(&mut self, on: bool) {
        self.haptics_on = on;
    }
    pub fn laptop(&self) -> bool {
        self.laptop
    }
    pub fn set_laptop(&mut self, on: bool) {
        self.laptop = on;
    }
    pub fn profile_auto(&self) -> bool {
        self.profile_auto
    }
    pub fn set_profile_auto(&mut self, on: bool) {
        self.profile_auto = on;
    }
    pub fn macro_dock_u8(&self) -> u8 {
        match self.macro_dock {
            Dock::Floating => 0,
            Dock::Left => 1,
            Dock::Right => 2,
        }
    }
    pub fn set_macro_dock_u8(&mut self, dock: u8) {
        self.macro_dock = match dock {
            1 => Dock::Left,
            2 => Dock::Right,
            _ => Dock::Floating,
        };
        if self.macro_dock != Dock::Floating {
            self.macro_shown = true;
        }
    }
    /// Pad size preset: 0 small, 1 medium, 2 large (Preferences).
    pub fn pad_preset(&self) -> u8 {
        if (self.pad_height - 0.30).abs() < 0.01 {
            0
        } else if (self.pad_height - 0.60).abs() < 0.01 {
            2
        } else {
            1
        }
    }
    pub fn set_pad_preset(&mut self, preset: u8) {
        (self.pad_height, self.pad_width) = match preset {
            0 => (0.30, 0.50),
            2 => (0.60, 0.95),
            _ => (PAD_HEIGHT, PAD_WIDTH),
        };
    }

    /// The cursor's gain at a finger speed: the sensitivity setting scaled by the
    /// acceleration curve — about half of it for a creeping finger, about one and two
    /// thirds of it for a fast throw, smoothly between, as a real touchpad does.
    fn accel_gain(&self, speed: f32) -> f32 {
        let speed = if speed.is_finite() { speed.max(0.0) } else { 0.0 };
        self.gain * (0.55 + 1.1 * speed / (speed + 450.0))
    }

    /// Send a macro's key chord: press and release with exactly the chord's modifiers, so a
    /// latched CTRL/SHIFT does not turn D into Ctrl+D.
    fn send_macro(&mut self, index: u8, out: &mut Vec<Event>) {
        let (_, key, modifiers) = macro_def(index);
        for pressed in [true, false] {
            out.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        }
        self.haptics.push(Haptic::Tap);
    }

    /// Fire a macro slot: a chord goes out as keys, a command queues for the host.
    fn send_slot(&mut self, slot: &MacroSlot, out: &mut Vec<Event>) {
        match slot {
            MacroSlot::Empty => {}
            MacroSlot::Chord(index) => self.send_macro(*index, out),
            MacroSlot::Command(id) => {
                self.run_queue.push(id.clone());
                self.haptics.push(Haptic::Tap);
            }
        }
    }

    /// Rewrite one frame's input: the islands' fingers come out, mouse events at the cursor go
    /// in. `now` is seconds on any steady clock. True while an island holds a finger, so the
    /// caller spoils the multi-finger taps and keeps frames coming.
    pub fn process(&mut self, events: &mut Vec<Event>, screen: Rect, now: f64) -> bool {
        self.screen = Some(screen);
        let cursor = *self.cursor.get_or_insert_with(|| egui::pos2(screen.center().x, screen.top() + screen.height() * 0.35));
        self.cursor = Some(self.clamp_cursor(cursor, screen));
        self.batch.clear();
        self.batch_cancels.clear();
        let mut out: Vec<Event> = std::mem::take(&mut self.pending);
        for event in std::mem::take(events) {
            match event {
                Event::Touch { .. } => self.touch(event, screen, now, &mut out),
                // The picker's search filter takes typed text while it is open.
                Event::Text(text) if self.picker.is_some() => {
                    if let Some(picker) = &mut self.picker {
                        picker.filter.push_str(&text);
                        picker.scroll = 0.0;
                    }
                }
                Event::Key { key: egui::Key::Backspace, pressed: true, .. } if self.picker.is_some() => {
                    if let Some(picker) = &mut self.picker {
                        picker.filter.pop();
                        picker.scroll = 0.0;
                    }
                }
                Event::Key { key: egui::Key::Escape, pressed: true, .. } if self.picker.is_some() => {
                    self.picker = None;
                }
                Event::PointerMoved(_) | Event::PointerGone => {
                    let gone = matches!(event, Event::PointerGone);
                    if self.canvas_pending() {
                        // The canvas candidate's pointer events wait with its touch: replayed
                        // untouched if the gesture is the app's, dropped if it is the pie.
                        self.canvas_buffer.push(event);
                    } else if !self.pointer_is_ours() {
                        out.push(event);
                    }
                    if gone {
                        self.suppress_pointer = false;
                        if self.canvas_lifted {
                            self.pointer_touch = None;
                        }
                    }
                }
                Event::PointerButton { button: PointerButton::Primary, .. } if self.canvas_pending() => {
                    self.canvas_buffer.push(event);
                }
                Event::PointerButton { button: PointerButton::Primary, .. } if self.pointer_is_ours() => {}
                Event::PointerButton { .. } => {
                    // A direct touch's click carries the latched modifiers and MULTI's
                    // SHIFT in its own event too, not only in the frame's.
                    let mut event = event;
                    if let Event::PointerButton { modifiers, .. } = &mut event {
                        *modifiers |= self.modifiers();
                    }
                    out.push(event);
                }
                _ => out.push(event),
            }
        }
        if self.canvas_lifted {
            // The candidate lifted as a tap: its held-back press and release go to the
            // app now, in order, as one tap.
            self.replay_canvas(&mut out);
        }
        self.long_presses(now, &mut out);
        self.update_magnifier(now);
        // Latched CTRL/SHIFT read as held keys for the whole frame, so selection clicks and
        // drags at the cursor add/toggle as a keyboard's would: egui takes its frame modifiers
        // from `ModifiersChanged` (and keeps them until the next one), so send the latched set
        // every frame it is held, and one clearing event when it lets go. Last in the batch, so
        // a real keyboard's event this frame does not override the latch; with nothing latched
        // and nothing to clear, send nothing and leave a real keyboard alone.
        let mods = self.modifiers();
        if mods != Modifiers::NONE || self.frame_mods != Modifiers::NONE {
            out.push(Event::ModifiersChanged(mods));
            self.frame_mods = mods;
        }
        *events = out;
        // True while an island (or the open pie) holds a finger, so the caller spoils
        // the multi-finger taps. A mere canvas candidate does not: its gesture may
        // still become the app's own two-finger tap.
        self.pie.is_some() || self.fingers.iter().any(|f| f.role != Role::Canvas)
    }

    /// A canvas finger is still deciding between the app's touch and the pie.
    fn canvas_pending(&self) -> bool {
        self.pie.is_none() && (self.canvas_lifted || self.fingers.iter().any(|f| f.role == Role::Canvas))
    }

    /// Hand the canvas candidate's held-back events to the app untouched: the gesture
    /// was a tap, a drag or a second finger joining, never the pie.
    fn replay_canvas(&mut self, out: &mut Vec<Event>) {
        // The press waited undecided, so it never got the latched modifiers (MULTI's
        // SHIFT above all) the live path stamps on; stamp them now, at replay.
        let modifiers = self.modifiers();
        for event in &mut self.canvas_buffer {
            if let Event::PointerButton { modifiers: carried, .. } = event {
                *carried |= modifiers;
            }
        }
        out.append(&mut self.canvas_buffer);
        self.fingers.retain(|f| f.role != Role::Canvas);
        self.canvas_lifted = false;
    }

    /// The cursor kept on the screen, and in the laptop layout above the hinge, where the
    /// model is.
    fn clamp_cursor(&self, cursor: Pos2, screen: Rect) -> Pos2 {
        let max = if self.laptop { egui::pos2(screen.right(), (self.hinge(screen) - 2.0).max(screen.top())) } else { screen.max };
        cursor.clamp(screen.min, max.max(screen.min))
    }

    /// The magnifier's gate, checked every frame: pad touch only, and the bubble
    /// appears only once the (first) pad finger has stayed within 1 cm
    /// ([`Touchpad::magnifier_slop`]) for the magnifier delay — a quick pad slide
    /// never flashes it. Leaving the circle before the delay is up restarts the
    /// circle where the finger is. Once up, the bubble stays only while the
    /// cursor stays within 10 mm of where it settled: a bigger move takes it
    /// down and starts a fresh settle circle where the finger is, so it returns
    /// only once the finger has settled within 1 cm for the delay again (and
    /// stays down while it keeps moving). A direct touch on the model never
    /// raises it: that gesture is the pie's.
    fn update_magnifier(&mut self, now: f64) {
        let pad_finger = self.fingers.iter().find(|f| f.role == Role::Pad).map(|f| f.at);
        if !self.enabled || !self.magnifier_on || pad_finger.is_none() {
            self.magnifier_anchor = None;
            self.magnifier_shown = false;
            self.magnifier_cursor = None;
            return;
        }
        let at = pad_finger.unwrap_or_default();
        if self.magnifier_shown {
            match (self.magnifier_cursor, self.cursor) {
                (Some(settled), Some(cursor)) if settled.distance(cursor) > self.magnifier_slop => {
                    self.magnifier_shown = false;
                    self.magnifier_cursor = None;
                    self.magnifier_anchor = Some((at, now));
                }
                (None, Some(cursor)) => self.magnifier_cursor = Some(cursor),
                _ => {}
            }
            return;
        }
        match self.magnifier_anchor {
            None => self.magnifier_anchor = Some((at, now)),
            Some((anchor, _)) if anchor.distance(at) > self.magnifier_slop => {
                self.magnifier_anchor = Some((at, now));
            }
            Some((_, since)) if now - since >= self.magnifier_delay => {
                self.magnifier_shown = true;
                self.magnifier_cursor = self.cursor;
            }
            Some(_) => {}
        }
    }

    /// The long presses, checked every frame while a finger is held: RIGHT held still opens
    /// the pie at the cursor, a macro held still cycles its slot. Neither fires twice in
    /// one hold.
    fn long_presses(&mut self, now: f64, out: &mut Vec<Event>) {
        // A finger held still on the model opens the pie at the touch point, pad on or
        // off: the held-back press is dropped, so the app never clicks or arms Select
        // Other under it, and the finger is the pie's from here (its raw-stream lift
        // becomes a cancel, see `batch_cancels`).
        if self.pie.is_none()
            && let Some(finger) = self.fingers.iter().find(|f| f.role == Role::Canvas && f.strayed <= HOLD_SLOP && now - f.since >= PIE_HOLD)
        {
            let (id, centre) = (finger.id, finger.at);
            self.canvas_buffer.clear();
            self.cursor = Some(centre);
            self.pie = Some(Pie { centre, steer_from: centre, selected: None, left_centre: false });
            self.haptics.push(Haptic::Pie);
            self.batch.push(id.0);
            out.push(Event::PointerMoved(centre));
        }
        if self.jobb_pending && self.pie.is_none() {
            let held = self.fingers.iter().find(|f| f.role == Role::Jobb).is_some_and(|f| now - f.since >= PIE_HOLD && f.strayed <= HOLD_SLOP);
            if held {
                self.jobb_pending = false;
                if let Some(cursor) = self.cursor {
                    self.pie = Some(Pie {
                        centre: cursor,
                        steer_from: self.fingers.iter().find(|f| f.role == Role::Jobb).map_or(cursor, |f| f.landed),
                        selected: None,
                        left_centre: false,
                    });
                    self.haptics.push(Haptic::Pie);
                    out.push(Event::PointerMoved(cursor));
                }
            }
        }
        let mut assign = None;
        for finger in &mut self.fingers {
            // Only the nine customizable slots take a long press; the recent
            // row is fixed, so holding it does nothing (and its lift is not a
            // tap either: `cycled` eats it).
            if let Role::Macro(slot) = finger.role
                && !finger.cycled
                && now - finger.since >= MACRO_HOLD
                && finger.strayed <= HOLD_SLOP
            {
                finger.cycled = true;
                if usize::from(slot) >= MAC_RECENT {
                    assign = Some(slot - MAC_RECENT as u8);
                }
            }
        }
        if let Some(slot) = assign {
            // A held macro opens the command picker for that slot: every chord
            // and every app command is assignable from there.
            self.picker = Some(Picker { slot: Some(slot), filter: String::new(), scroll: 0.0 });
            self.haptics.push(Haptic::Latch);
        }
    }

    /// The app's mode this frame: a sketch being edited selects the sketch macro
    /// profile, anything else the model one — while the profile switch is on Auto.
    pub fn set_profile(&mut self, sketch: bool) {
        if self.profile_auto {
            self.profile = usize::from(sketch);
        }
    }

    /// Whether an island finger is down, so the caller keeps frames coming while it is
    /// held: a finger held perfectly still sends no input events, and without frames
    /// [`Touchpad::long_presses`] never gets to fire.
    pub fn holding(&self) -> bool {
        !self.fingers.is_empty()
    }

    /// Seconds until the next pending long press (RIGHT's pie, a macro's cycle) is due, for
    /// the caller to wake a frame then even if nothing else repaints. `None` when no hold
    /// is pending; a finger that already strayed past [`HOLD_SLOP`] will never fire, so it
    /// asks for no wake.
    pub fn hold_repaint_delay(&self, now: f64) -> Option<f32> {
        let mut due: Option<f64> = None;
        let mut consider = |at: f64| due = Some(due.map_or(at, |earliest: f64| earliest.min(at)));
        if self.jobb_pending && self.pie.is_none() {
            for finger in self.fingers.iter().filter(|f| f.role == Role::Jobb && f.strayed <= HOLD_SLOP) {
                consider(finger.since + PIE_HOLD);
            }
        }
        // The magnifier bubble is due when the pad finger's circle has held for the
        // delay, even if the finger never moves again.
        if self.enabled
            && self.magnifier_on
            && !self.magnifier_shown
            && self.pad_fingers() > 0
            && let Some((_, since)) = self.magnifier_anchor
        {
            consider(since + self.magnifier_delay);
        }
        for finger in &self.fingers {
            if matches!(finger.role, Role::Macro(_)) && !finger.cycled && finger.strayed <= HOLD_SLOP {
                consider(finger.since + MACRO_HOLD);
            }
            if finger.role == Role::Canvas && self.pie.is_none() && finger.strayed <= HOLD_SLOP {
                consider(finger.since + PIE_HOLD);
            }
        }
        due.map(|at| (at - now).max(0.0) as f32)
    }

    /// Whether egui-winit's pointer events right now belong to a finger on the islands.
    fn pointer_is_ours(&self) -> bool {
        self.suppress_pointer || self.pointer_touch.is_some_and(|id| self.fingers.iter().any(|f| f.id == id))
    }

    fn pad_fingers(&self) -> usize {
        self.fingers.iter().filter(|f| f.role == Role::Pad).count()
    }

    /// One touch event: the islands' own are eaten and acted on, the rest pass through.
    fn touch(&mut self, event: Event, screen: Rect, now: f64, out: &mut Vec<Event>) {
        let Event::Touch { id, phase, pos, .. } = event else { return };
        let role = self.fingers.iter().find(|f| f.id == id).map(|f| f.role);
        match phase {
            TouchPhase::Start => {
                if self.pointer_touch.is_none() {
                    self.pointer_touch = Some(id);
                    // A fresh contact is a fresh pointer: whatever the last finger's
                    // suppression was for, it does not carry over if its PointerGone
                    // never came (the pie finger's press never reached egui).
                    self.suppress_pointer = false;
                }
                // A second finger decides for the canvas candidate: the gesture is the
                // app's (two-finger right-click or zoom, or an island finger joining),
                // so its held-back press goes out untouched before this finger.
                if self.canvas_pending() && !self.canvas_lifted {
                    self.replay_canvas(out);
                }
                match self.role_at(screen, pos) {
                    Some(role) if self.pad_fingers() < 3 || role != Role::Pad => {
                        self.land(id, role, pos, screen, now, out);
                        self.batch.push(id.0);
                    }
                    _ if self.pie.is_some() => {
                        // Steering the pie: another finger is eaten, never a zoom.
                        self.canvas_down += 1;
                        self.land(id, Role::Ignored, pos, screen, now, out);
                        self.batch.push(id.0);
                    }
                    _ if self.canvas_candidate_at(pos) => {
                        // Held back while the gesture decides; not in the batch, so the
                        // raw pointer stream still sees the contact for navigation and
                        // the multi-finger taps if it turns out to be the app's.
                        self.canvas_down += 1;
                        self.land(id, Role::Canvas, pos, screen, now, out);
                        self.canvas_buffer.push(event);
                    }
                    _ => {
                        self.canvas_down += 1;
                        out.push(event);
                    }
                }
            }
            TouchPhase::Move if role == Some(Role::Canvas) && self.pie.is_none() => {
                if let Some(finger) = self.fingers.iter_mut().find(|f| f.id == id) {
                    finger.at = pos;
                    finger.strayed = finger.strayed.max(finger.landed.distance(pos));
                }
                self.canvas_buffer.push(event);
                // Slid past the hold slop: a drag (orbit, box, a tool's), the
                // app's, and the pie is cancelled cleanly by the replay.
                if self.fingers.iter().any(|f| f.id == id && f.strayed > HOLD_SLOP) {
                    self.replay_canvas(out);
                }
            }
            TouchPhase::Move if role.is_some() => {
                self.batch.push(id.0);
                self.slide(id, pos, screen, now, out);
            }
            TouchPhase::End | TouchPhase::Cancel if role == Some(Role::Canvas) && self.pie.is_none() => {
                self.fingers.retain(|f| f.id != id);
                self.canvas_down = self.canvas_down.saturating_sub(1);
                if phase == TouchPhase::Cancel {
                    // The platform took it back: the app never saw the press, so it
                    // never sees the cancel either.
                    self.canvas_buffer.clear();
                    if self.pointer_touch == Some(id) {
                        self.pointer_touch = None;
                        self.suppress_pointer = true;
                    }
                } else {
                    // A tap: the release and pointer-gone following in this frame join
                    // the buffer, and `process` replays the whole tap.
                    self.canvas_buffer.push(event);
                    self.canvas_lifted = true;
                }
            }
            TouchPhase::End | TouchPhase::Cancel if role.is_some() => {
                self.batch.push(id.0);
                if role == Some(Role::Canvas) {
                    // The pie finger's press reached the raw stream before the pie
                    // claimed it: its lift there becomes a cancel, not a removal.
                    self.batch_cancels.push(id.0);
                    self.canvas_down = self.canvas_down.saturating_sub(1);
                }
                if role == Some(Role::Ignored) {
                    self.canvas_down = self.canvas_down.saturating_sub(1);
                }
                if self.pointer_touch == Some(id) {
                    self.pointer_touch = None;
                    self.suppress_pointer = true;
                }
                self.lift(id, pos, phase == TouchPhase::Cancel, screen, now, out);
            }
            _ => {
                if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                    self.canvas_down = self.canvas_down.saturating_sub(1);
                    if self.pointer_touch == Some(id) {
                        self.pointer_touch = None;
                    }
                }
                out.push(event);
            }
        }
    }

    /// A finger landing at `pos` may become the canvas pie: on the model below the
    /// toolbar, alone, with nothing else held and no picker up. Pad on or off.
    fn canvas_candidate_at(&self, pos: Pos2) -> bool {
        !self.picker.is_some()
            && self.fingers.is_empty()
            && self.canvas_down == 0
            && pos.y >= self.toolbar_bottom
            && self.canvas.is_some_and(|canvas| canvas.contains(pos))
    }

    /// A finger landed on an island part.
    fn land(&mut self, id: TouchId, role: Role, pos: Pos2, screen: Rect, now: f64, out: &mut Vec<Event>) {
        let grab = if role == Role::MacroGrip { pos - self.macro_island(screen).min } else { pos - self.btn_island(screen).min };
        match role {
            Role::Pad => {
                if self.pad_fingers() == 0 {
                    // A fresh pad touch starts a fresh magnifier circle.
                    self.magnifier_anchor = None;
                    self.magnifier_shown = false;
                    self.magnifier_cursor = None;
                    self.speed = 0.0;
                    self.last_move = None;
                    self.gesture_start = now;
                    self.gesture_peak = 0;
                    self.gesture_stray = 0.0;
                    self.scrolling = false;
                    self.drag_armed = self.last_tap.is_some_and(|t| now - t <= DOUBLE_TAP_TIME) && !self.dragging;
                } else {
                    self.drag_armed = false;
                }
                self.gesture_peak = self.gesture_peak.max(self.pad_fingers() + 1);
            }
            Role::Bal => {
                if !self.dragging {
                    self.dragging = true;
                    self.bal_held = true;
                    self.haptics.push(Haptic::Tap);
                    if let Some(cursor) = self.cursor {
                        out.push(Event::PointerMoved(cursor));
                        out.push(button(cursor, PointerButton::Primary, true, self.modifiers()));
                    }
                }
            }
            Role::Jobb => {
                // No press yet: the gesture decides (tap, slide, hold) in slide/lift.
                if !self.jobb_held && self.pie.is_none() {
                    self.jobb_pending = true;
                }
            }
            Role::Ctrl => {
                self.ctrl = !self.ctrl;
                self.haptics.push(Haptic::Latch);
            }
            Role::Shift => {
                self.shift = !self.shift;
                self.haptics.push(Haptic::Latch);
            }
            Role::MacroGrip => self.just_undocked = false,
            Role::SensSlider => self.set_gain_at(screen, pos),
            _ => {}
        }
        self.fingers.push(Finger { id, role, landed: pos, at: pos, strayed: 0.0, grab, since: now, cycled: false });
    }

    /// A finger on the islands slid to `pos`.
    fn slide(&mut self, id: TouchId, pos: Pos2, screen: Rect, now: f64, out: &mut Vec<Event>) {
        let Some(finger) = self.fingers.iter_mut().find(|f| f.id == id) else { return };
        let delta = pos - finger.at;
        finger.at = pos;
        finger.strayed = finger.strayed.max(finger.landed.distance(pos));
        let (role, strayed, grab) = (finger.role, finger.strayed, finger.grab);
        match role {
            Role::Pad => match self.pad_fingers() {
                1 => {
                    if self.drag_armed && strayed > DRAG_SLOP && !self.dragging {
                        self.dragging = true;
                        self.drag_armed = false;
                        if let Some(cursor) = self.cursor {
                            out.push(Event::PointerMoved(cursor));
                            out.push(button(cursor, PointerButton::Primary, true, self.modifiers()));
                        }
                    }
                    // The acceleration curve: this move's finger speed, smoothed, sets the
                    // gain, so a creep stays fine and a throw crosses the model.
                    let dt = self.last_move.map_or(0.0, |last| now - last);
                    if dt > 0.001 && dt < 0.25 {
                        let instant = delta.length() / dt as f32;
                        self.speed = if self.speed > 0.0 { self.speed * 0.5 + instant * 0.5 } else { instant };
                    } else if dt >= 0.25 {
                        self.speed = 0.0;
                    }
                    self.last_move = Some(now);
                    let gain = self.accel_gain(self.speed);
                    self.move_cursor(delta * gain, screen, out);
                }
                // Two fingers scroll: the wheel at the cursor, the content following the
                // fingers (natural scrolling), averaged over the two.
                2 if strayed > TAP_SLOP && !self.bal_held => {
                    if !self.scrolling {
                        self.scrolling = true;
                        out.push(wheel(Vec2::ZERO, TouchPhase::Start, self.modifiers()));
                    }
                    out.push(wheel(delta / 2.0, TouchPhase::Move, self.modifiers()));
                }
                _ => {}
            },
            Role::Jobb | Role::Canvas => {
                if let Some(pie) = &mut self.pie {
                    // Steer by the finger's direction from the pie's steering origin.
                    let offset = pos - pie.steer_from;
                    if offset.length() < PIE_CENTRE {
                        pie.selected = None;
                    } else {
                        pie.left_centre = true;
                        let angle = offset.y.atan2(offset.x) + std::f32::consts::FRAC_PI_2;
                        let step = std::f32::consts::TAU / PIE_SLICES.len() as f32;
                        let index = ((angle + step / 2.0).rem_euclid(std::f32::consts::TAU) / step) as usize;
                        pie.selected = Some(index.min(PIE_SLICES.len() - 1));
                    }
                } else if self.jobb_pending && strayed > HOLD_SLOP {
                    // Slid well before the hold: a right-drag, press out now. Drift within
                    // HOLD_SLOP is a settling finger, not a slide, and keeps the pie armed.
                    self.jobb_pending = false;
                    self.jobb_held = true;
                    if let Some(cursor) = self.cursor {
                        out.push(Event::PointerMoved(cursor));
                        out.push(button(cursor, PointerButton::Secondary, true, self.modifiers()));
                    }
                }
            }
            Role::Grip if !self.laptop => {
                let size = Self::btn_size();
                let from = self.btn_island(screen).min;
                let obstacles: Vec<Rect> = if self.attached || !self.macro_shown { Vec::new() } else { vec![self.macro_island(screen)] };
                let mut at = self.resolve_move(screen, size, from, pos - grab, &obstacles);
                if self.attached && self.macro_shown {
                    at = from + self.clamp_pair_delta(screen, at - from);
                }
                let moved = at - from;
                self.btn_frac = Some(island_frac_of(at, screen, size));
                if self.attached && self.macro_shown && moved != Vec2::ZERO {
                    // Locked together: the macro board follows by the same delta.
                    let macro_at = self.macro_island(screen).min + moved;
                    self.macro_dock = Dock::Floating;
                    self.macro_frac = Some(island_frac_of(macro_at, screen, self.macro_size()));
                }
            }
            Role::MacroGrip if !self.laptop => {
                let size = self.macro_size();
                if self.macro_dock != Dock::Floating {
                    // Docked boards slide up and down their side; dragging well
                    // inward undocks them where the finger is.
                    let island = self.macro_island(screen);
                    let inward = match self.macro_dock {
                        Dock::Left => pos.x - island.right(),
                        Dock::Right => island.left() - pos.x,
                        Dock::Floating => 0.0,
                    };
                    if inward > 70.0 {
                        self.macro_dock = Dock::Floating;
                        self.just_undocked = true;
                        let at = self.resolve_move(screen, size, island.min, pos - grab, &[self.btn_island(screen)]);
                        self.macro_frac = Some(island_frac_of(at, screen, size));
                    } else {
                        let travel = (screen.height() - EDGE * 2.0 - size.y).max(1.0);
                        self.macro_dock_y = ((pos.y - grab.y - screen.top() - EDGE) / travel).clamp(0.0, 1.0);
                        if self.attached {
                            self.snap_attached(screen);
                        }
                    }
                } else {
                    let from = self.macro_island(screen).min;
                    let obstacles: Vec<Rect> = if self.attached { Vec::new() } else { vec![self.btn_island(screen)] };
                    let mut at = self.resolve_move(screen, size, from, pos - grab, &obstacles);
                    if self.attached {
                        at = from + self.clamp_pair_delta(screen, at - from);
                    }
                    let moved = at - from;
                    self.macro_frac = Some(island_frac_of(at, screen, size));
                    if self.attached && moved != Vec2::ZERO {
                        let btn_at = self.btn_island(screen).min + moved;
                        self.btn_frac = Some(island_frac_of(btn_at, screen, Self::btn_size()));
                    }
                }
            }
            Role::PickerList | Role::PickerItem(_) => {
                if let Some(picker) = &mut self.picker {
                    picker.scroll = (picker.scroll - delta.y / 44.0).max(0.0);
                }
            }
            Role::ResizeHeight => {
                if self.laptop {
                    self.split = ((pos.y - screen.top()) / screen.height()).clamp(SPLIT_RANGE.0, SPLIT_RANGE.1);
                } else {
                    let pad = self.pad(screen);
                    self.pad_height = ((pad.bottom() - pos.y) / screen.height()).clamp(PAD_HEIGHT_RANGE.0, PAD_HEIGHT_RANGE.1);
                }
            }
            Role::ResizeWidth => {
                let pad = self.pad(screen);
                self.pad_width = ((pad.right() - pos.x) / screen.width()).clamp(PAD_WIDTH_RANGE.0, PAD_WIDTH_RANGE.1);
            }
            Role::MacroGrip => self.just_undocked = false,
            Role::SensSlider => self.set_gain_at(screen, pos),
            _ => {}
        }
    }

    /// Move the cursor by `delta`, clamped to the screen, and tell egui.
    fn move_cursor(&mut self, delta: Vec2, screen: Rect, out: &mut Vec<Event>) {
        let Some(cursor) = self.cursor else { return };
        let moved = self.clamp_cursor(cursor + delta, screen);
        if moved != cursor {
            self.cursor = Some(moved);
            out.push(Event::PointerMoved(moved));
        }
    }

    /// A finger lifted (or was cancelled) at `pos`.
    fn lift(&mut self, id: TouchId, pos: Pos2, cancelled: bool, screen: Rect, now: f64, out: &mut Vec<Event>) {
        let Some(index) = self.fingers.iter().position(|f| f.id == id) else { return };
        let finger = self.fingers.remove(index);
        let strayed = finger.strayed.max(finger.landed.distance(pos));
        let tap = !cancelled && strayed <= TAP_SLOP;
        // RIGHT and the macros forgive a settling finger's drift on lift too, matching the
        // hold that drift no longer cancels.
        let tap_hold = !cancelled && strayed <= HOLD_SLOP;
        match finger.role {
            Role::Pad => self.pad_lift(cancelled, strayed, now, out),
            Role::Bal => {
                if self.bal_held {
                    self.bal_held = false;
                    self.dragging = false;
                    if let Some(cursor) = self.cursor {
                        out.push(button(cursor, PointerButton::Primary, false, self.modifiers()));
                    }
                }
            }
            Role::Jobb | Role::Canvas => {
                if let Some(pie) = self.pie.take() {
                    // A slice runs its action; the centre runs SEARCH, unless the finger
                    // went out and came back, which cancels.
                    let fire = match pie.selected {
                        Some(index) => PIE_SLICES.get(index).map(|(_, action)| *action),
                        None if !pie.left_centre && !cancelled => Some(PieAction::Macro(7)),
                        None => None,
                    };
                    match fire {
                        Some(PieAction::Multi) => {
                            self.multi = !self.multi;
                            self.haptics.push(Haptic::Latch);
                        }
                        Some(PieAction::Macro(macro_index)) => {
                            self.send_macro(macro_index, out);
                            self.haptics.push(Haptic::Pie);
                        }
                        None => {}
                    }
                } else if self.jobb_held {
                    self.jobb_held = false;
                    if let Some(cursor) = self.cursor {
                        out.push(button(cursor, PointerButton::Secondary, false, self.modifiers()));
                    }
                } else if self.jobb_pending {
                    self.jobb_pending = false;
                    if tap_hold {
                        self.click(PointerButton::Secondary, out);
                    }
                }
            }
            Role::Macro(slot) => {
                if tap_hold
                    && !finger.cycled
                    && let Some(entry) = self.board_slot(usize::from(slot))
                {
                    self.send_slot(&entry, out);
                    self.note_recent(entry);
                }
            }
            Role::MacroExpand if tap => {
                self.macro_expanded = !self.macro_expanded;
                self.haptics.push(Haptic::Tap);
            }
            Role::MacroCmds if tap => {
                self.picker = Some(Picker { slot: None, filter: String::new(), scroll: 0.0 });
                self.haptics.push(Haptic::Tap);
            }
            Role::MacroFlip if tap => self.flip_attached(screen),
            Role::MacroAttach if tap => self.toggle_attach(screen),
            Role::PickerClose if tap => self.picker = None,
            Role::PickerItem(index) if tap => {
                let entry = self.picker_entries().get(usize::from(index)).map(|(slot, _, _)| slot.clone());
                if let (Some(entry), Some(picker)) = (entry, self.picker.take()) {
                    match picker.slot {
                        Some(slot) => {
                            if let Some(target) = self.macros[self.profile].get_mut(usize::from(slot)) {
                                *target = entry;
                            }
                            self.haptics.push(Haptic::Latch);
                        }
                        None => {
                            self.send_slot(&entry, out);
                            self.note_recent(entry);
                        }
                    }
                }
            }
            Role::SettingsEdge if tap => {
                // Straight to the Touchpad section, not general Preferences:
                // the host opens it (Ctrl+Comma would land on General).
                self.open_settings = true;
                self.haptics.push(Haptic::Tap);
            }
            Role::MacroGrip => {
                if tap {
                    if self.last_macro_grip_tap.is_some_and(|t| now - t <= DOUBLE_TAP_TIME) {
                        // Double-tap puts it home: floating again, wherever it was docked.
                        self.macro_frac = None;
                        self.macro_dock = Dock::Floating;
                        self.last_macro_grip_tap = None;
                    } else {
                        self.last_macro_grip_tap = Some(now);
                    }
                } else if !self.laptop && self.macro_dock == Dock::Floating && self.macro_frac.is_some() && !self.just_undocked {
                    // Released near a side edge: dock there, keeping its height.
                    let island = self.macro_island(screen);
                    if island.left() - screen.left() <= EDGE + DOCK_SNAP {
                        self.macro_dock = Dock::Left;
                    } else if screen.right() - island.right() <= EDGE + DOCK_SNAP {
                        self.macro_dock = Dock::Right;
                    }
                    if self.macro_dock != Dock::Floating {
                        let travel = (screen.height() - EDGE * 2.0 - island.height()).max(1.0);
                        self.macro_dock_y = ((island.top() - screen.top() - EDGE) / travel).clamp(0.0, 1.0);
                        self.haptics.push(Haptic::Snap);
                        if self.attached {
                            self.snap_attached(screen);
                        }
                    }
                }
            }
            Role::MacroClose if tap => self.macro_shown = false,
            Role::MacroChip if tap => self.toggle_macro_board(),
            Role::LaptopChip if tap => {
                self.laptop = !self.laptop;
                self.haptics.push(Haptic::Snap);
                if let Some(cursor) = self.cursor {
                    self.cursor = Some(self.clamp_cursor(cursor, screen));
                }
            }
            Role::Grip => {
                if tap {
                    if self.last_grip_tap.is_some_and(|t| now - t <= DOUBLE_TAP_TIME) {
                        self.btn_frac = None;
                        self.last_grip_tap = None;
                    } else {
                        self.last_grip_tap = Some(now);
                    }
                } else if !self.laptop && self.btn_frac.is_some() && !self.attached {
                    let at = self.btn_island(screen).min;
                    let target = docked(at, screen, Self::btn_size());
                    if target != at {
                        self.haptics.push(Haptic::Snap);
                    }
                    self.btn_frac = Some(island_frac_of(target, screen, Self::btn_size()));
                }
            }
            Role::Toggle if tap => self.set_enabled(!self.enabled),
            Role::SensChip if tap => self.sens_open = !self.sens_open,
            Role::HintClose if tap => self.hint_dismissed = true,
            _ => {}
        }
    }

    /// The last pad finger lifted: the gesture's click, if it was a tap.
    fn pad_lift(&mut self, cancelled: bool, lifted_stray: f32, now: f64, out: &mut Vec<Event>) {
        self.gesture_stray = self.gesture_stray.max(lifted_stray);
        if self.pad_fingers() > 0 {
            return;
        }
        let held = now - self.gesture_start;
        let strayed = self.gesture_stray;
        if self.scrolling {
            self.scrolling = false;
            out.push(wheel(Vec2::ZERO, TouchPhase::End, self.modifiers()));
        } else if self.dragging && !self.bal_held {
            self.dragging = false;
            if let Some(cursor) = self.cursor {
                out.push(button(cursor, PointerButton::Primary, false, self.modifiers()));
            }
            self.last_tap = None;
        } else if !cancelled && !self.bal_held && !self.jobb_held {
            match self.gesture_peak {
                1 if held <= TAP_TIME && strayed <= TAP_SLOP => {
                    self.click(PointerButton::Primary, out);
                    self.last_tap = Some(now);
                }
                2 if held <= TWO_TAP_TIME && strayed <= TWO_TAP_SLOP => {
                    self.click(PointerButton::Secondary, out);
                    self.last_tap = None;
                }
                _ => self.last_tap = None,
            }
        }
        self.drag_armed = false;
        self.gesture_peak = 0;
    }

    /// A click of `button` at the cursor, carrying the latched modifiers.
    fn click(&mut self, button_kind: PointerButton, out: &mut Vec<Event>) {
        if let Some(cursor) = self.cursor {
            out.push(Event::PointerMoved(cursor));
            out.push(button(cursor, button_kind, true, self.modifiers()));
            out.push(button(cursor, button_kind, false, self.modifiers()));
            self.haptics.push(Haptic::Tap);
        }
    }

    /// Set the gain from a touch on the sensitivity slider.
    fn set_gain_at(&mut self, screen: Rect, pos: Pos2) {
        let (_, track) = self.sens_panel(screen);
        let share = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
        self.gain = GAIN_RANGE.0 + share * (GAIN_RANGE.1 - GAIN_RANGE.0);
    }

    /// The islands' colours, from the UI theme's own visuals, faded by the
    /// opacity setting: the touchpad follows the theme, light or dark.
    fn palette(&self, ctx: &egui::Context) -> Palette {
        let visuals = &ctx.global_style().visuals;
        let fade = |color: Color32| fade(color, self.opacity);
        Palette {
            fill: fade(visuals.panel_fill),
            button: fade(visuals.widgets.inactive.bg_fill),
            edge: fade(visuals.widgets.noninteractive.bg_stroke.color),
            text: fade(visuals.text_color()),
            muted: fade(visuals.weak_text_color()),
            accent: fade(visuals.selection.stroke.color),
        }
    }

    /// Draw the toggle, and while on, the islands and the cursor, over the app. Taps are
    /// handled in [`Touchpad::process`]; this only paints.
    pub fn draw(&mut self, ctx: &egui::Context) {
        let screen = ctx.content_rect();
        self.screen = Some(screen);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("sc_touchpad")));
        if self.enabled {
            self.draw_islands(&painter, ctx, screen);
            self.draw_magnifier(ctx, &painter, screen);
            self.draw_picker(&painter, ctx, screen);
        }
        // The pie and the MULTI chip show pad on or off: they replace the buttons.
        self.draw_pie(&painter, ctx);
        if self.multi {
            let chip = Rect::from_min_size(egui::pos2(screen.left() + EDGE, self.toolbar_bottom.max(screen.top()) + 8.0), Vec2::new(76.0, 30.0));
            painter.rect_filled(chip, 10.0, Color32::from_rgb(124, 92, 246));
            painter.rect_stroke(chip, 10.0, Stroke::new(1.0, Color32::from_white_alpha(120)), egui::StrokeKind::Inside);
            painter.text(chip.center(), egui::Align2::CENTER_CENTER, "MULTI", egui::FontId::proportional(13.0), Color32::WHITE);
        }
        self.draw_toggle(&painter, ctx, screen);
    }

    fn draw_islands(&self, painter: &egui::Painter, ctx: &egui::Context, screen: Rect) {
        let palette = self.palette(ctx);
        let fill = palette.fill;
        let edge = Stroke::new(1.0, palette.edge);
        let pad = self.pad(screen);
        let island = self.btn_island(screen);
        // The dock preview while the grip drags the button island near an edge.
        if self.fingers.iter().any(|f| f.role == Role::Grip && f.strayed > TAP_SLOP) && self.btn_frac.is_some() {
            let target = docked(island.min, screen, Self::btn_size());
            if target != island.min {
                painter.rect_stroke(
                    Rect::from_min_size(target, Self::btn_size()),
                    14.0,
                    Stroke::new(2.0, Color32::from_rgb(80, 220, 120)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if self.macro_shown && self.fingers.iter().any(|f| f.role == Role::MacroGrip && f.strayed > TAP_SLOP) && self.macro_frac.is_some() {
            let island = self.macro_island(screen);
            let target = docked(island.min, screen, self.macro_size());
            if target != island.min {
                painter.rect_stroke(
                    Rect::from_min_size(target, self.macro_size()),
                    14.0,
                    Stroke::new(2.0, Color32::from_rgb(80, 220, 120)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        // The hinge line in the laptop layout, so the fold reads as the boundary it is.
        if self.laptop {
            let y = self.hinge(screen);
            painter.line_segment([egui::pos2(screen.left() + EDGE, y), egui::pos2(screen.right() - EDGE, y)], Stroke::new(2.0, palette.muted));
        }
        // The pad island, dotted.
        painter.rect_filled(pad, 16.0, fill);
        painter.rect_stroke(pad, 16.0, edge, egui::StrokeKind::Inside);
        let mut y = pad.top() + 18.0;
        while y < pad.bottom() - 10.0 {
            let mut x = pad.left() + 18.0;
            while x < pad.right() - 10.0 {
                painter.circle_filled(egui::pos2(x, y), 1.4, palette.muted);
                x += 24.0;
            }
            y += 24.0;
        }
        // Resize handles: pills on the top and left edges.
        for (role, zone) in self.resize_zones(screen) {
            let held = self.fingers.iter().any(|f| f.role == role);
            let pill = if role == Role::ResizeHeight {
                Rect::from_center_size(zone.center(), Vec2::new(56.0, 8.0))
            } else {
                Rect::from_center_size(zone.center(), Vec2::new(8.0, 56.0))
            };
            painter.rect_filled(pill, 4.0, if held { palette.text } else { palette.muted });
        }
        // The hint, closable with its ×.
        if !self.hint_dismissed {
            painter.text(
                pad.left_top() + Vec2::new(14.0, 10.0),
                egui::Align2::LEFT_TOP,
                "Tap: click · hold LEFT: drag · hold RIGHT or the model: pie · hold macro: change · MACRO chip: board · 2 fingers: right-click / zoom",
                egui::FontId::proportional(11.5),
                palette.muted,
            );
            let close = self.hint_close(screen).center();
            for (a, b) in [(Vec2::new(-6.0, -6.0), Vec2::new(6.0, 6.0)), (Vec2::new(6.0, -6.0), Vec2::new(-6.0, 6.0))] {
                painter.line_segment([close + a, close + b], Stroke::new(2.0, palette.text));
            }
        }
        // The button island.
        painter.rect_filled(island, 14.0, fill);
        painter.rect_stroke(island, 14.0, edge, egui::StrokeKind::Inside);
        for (role, rect) in Self::btn_rows(island) {
            let (label, lit) = match role {
                Role::Grip => ("BUTTONS", false),
                Role::Bal => ("LEFT", self.bal_held),
                // Lit from the moment the finger lands, so a hold visibly registers while
                // the pie is still arming.
                Role::Jobb => ("RIGHT", self.jobb_held || self.jobb_pending || self.pie.is_some()),
                Role::Ctrl => ("CTRL", self.ctrl),
                Role::Shift => ("SHIFT", self.shift),
                _ => ("", false),
            };
            if role == Role::Grip {
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), palette.muted);
                continue;
            }
            let bg = if lit { palette.accent } else { palette.button };
            painter.rect_filled(rect, 10.0, bg);
            painter.rect_stroke(rect, 10.0, edge, egui::StrokeKind::Inside);
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(14.0), palette.text);
        }
        // The macro island: header (profile, expand, close), the slot grid, and
        // the Commands / Flip / Attach footer, in the UI's own visual language.
        if self.macro_shown {
            let island = self.macro_island(screen);
            painter.rect_filled(island, 14.0, fill);
            let island_edge = if self.attached { Stroke::new(2.0, palette.accent) } else { edge };
            painter.rect_stroke(island, 14.0, island_edge, egui::StrokeKind::Inside);
            for (role, rect) in self.macro_cells(island) {
                match role {
                    Role::MacroGrip => {
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            if self.profile == 1 { "SKETCH" } else { "MODEL" },
                            egui::FontId::proportional(11.0),
                            palette.muted,
                        );
                    }
                    Role::MacroExpand => {
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            if self.macro_expanded { "^" } else { "v" },
                            egui::FontId::proportional(14.0),
                            palette.text,
                        );
                    }
                    Role::MacroClose => {
                        let close = rect.center();
                        for (a, b) in [(Vec2::new(-5.0, -5.0), Vec2::new(5.0, 5.0)), (Vec2::new(5.0, -5.0), Vec2::new(-5.0, 5.0))] {
                            painter.line_segment([close + a, close + b], Stroke::new(2.0, palette.text));
                        }
                    }
                    Role::Macro(slot) => {
                        let held = self.fingers.iter().any(|f| f.role == role);
                        let bg = if held { palette.accent } else { palette.button };
                        painter.rect_filled(rect, 8.0, bg);
                        // The recent row (top) wears the accent edge: fixed,
                        // not customizable; the nine below keep the plain edge.
                        let cell_edge = if usize::from(slot) < MAC_RECENT { Stroke::new(1.5, palette.accent) } else { edge };
                        painter.rect_stroke(rect, 8.0, cell_edge, egui::StrokeKind::Inside);
                        let label = self.board_slot(usize::from(slot)).map_or_else(String::new, |entry| self.slot_label(&entry));
                        let label: String = label.chars().take(9).collect();
                        painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(10.5), palette.text);
                    }
                    Role::MacroCmds | Role::MacroFlip | Role::MacroAttach => {
                        let lit = role == Role::MacroAttach && self.attached;
                        let bg = if lit { palette.accent } else { palette.button };
                        painter.rect_filled(rect, 8.0, bg);
                        painter.rect_stroke(rect, 8.0, edge, egui::StrokeKind::Inside);
                        let label = match role {
                            Role::MacroCmds => "Cmds",
                            Role::MacroFlip => "Flip",
                            _ => {
                                if self.attached {
                                    "Detach"
                                } else {
                                    "Attach"
                                }
                            }
                        };
                        painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), palette.text);
                    }
                    _ => {}
                }
            }
        }
        // The MACRO chip, always there, lit while the board is open: it toggles it.
        {
            let chip = self.macro_chip_rect(screen);
            painter.rect_filled(chip, 10.0, if self.macro_shown { palette.accent } else { fill });
            painter.rect_stroke(chip, 10.0, edge, egui::StrokeKind::Inside);
            painter.text(chip.center(), egui::Align2::CENTER_CENTER, "MACRO", egui::FontId::proportional(12.0), palette.text);
        }
        // The LAPTOP chip, lit while the laptop layout is on.
        let chip = self.laptop_chip_rect(screen);
        painter.rect_filled(chip, 10.0, if self.laptop { palette.accent } else { fill });
        painter.rect_stroke(chip, 10.0, edge, egui::StrokeKind::Inside);
        painter.text(chip.center(), egui::Align2::CENTER_CENTER, "LAPTOP", egui::FontId::proportional(12.0), palette.text);
        // The settings button on the pad's edge: Preferences, no separate menu.
        {
            let rect = self.settings_edge_rect(screen);
            painter.rect_filled(rect, 10.0, fill);
            painter.rect_stroke(rect, 10.0, edge, egui::StrokeKind::Inside);
            // Sliders icon, drawn: three lines with knobs.
            for (n, knob) in [-8.0, 4.0, -3.0].into_iter().enumerate() {
                let y = rect.center().y + (n as f32 - 1.0) * 10.0;
                painter.line_segment([egui::pos2(rect.center().x - 11.0, y), egui::pos2(rect.center().x + 11.0, y)], Stroke::new(2.0, palette.muted));
                painter.circle_filled(egui::pos2(rect.center().x + knob, y), 3.5, palette.text);
            }
        }
        // The sensitivity chip, and its panel while open.
        let chip = self.chip_rect(screen);
        painter.rect_filled(chip, 10.0, fill);
        painter.rect_stroke(chip, 10.0, edge, egui::StrokeKind::Inside);
        painter.text(chip.center(), egui::Align2::CENTER_CENTER, format!("{:.2}×", self.gain), egui::FontId::proportional(13.0), palette.text);
        if self.sens_open {
            let (panel, track) = self.sens_panel(screen);
            painter.rect_filled(panel, 12.0, fill);
            painter.rect_stroke(panel, 12.0, edge, egui::StrokeKind::Inside);
            painter.text(
                panel.left_top() + Vec2::new(16.0, 8.0),
                egui::Align2::LEFT_TOP,
                format!("Sensitivity {:.2}×", self.gain),
                egui::FontId::proportional(13.0),
                palette.text,
            );
            let share = (self.gain - GAIN_RANGE.0) / (GAIN_RANGE.1 - GAIN_RANGE.0);
            let knob = egui::pos2(track.left() + share * track.width(), track.center().y);
            painter.rect_filled(Rect::from_center_size(track.center(), Vec2::new(track.width(), 6.0)), 3.0, palette.muted);
            painter.circle_filled(knob, 11.0, palette.text);
        }
        // The cursor: a white halo under the accent ring, so it reads on any model colour,
        // with the latched modifiers named beside it.
        if let Some(cursor) = self.cursor {
            let accent = ctx.global_style().visuals.selection.stroke.color;
            painter.circle_stroke(cursor, 15.0, Stroke::new(3.5, palette.text));
            painter.circle_stroke(cursor, 14.0, Stroke::new(2.0, accent));
            for (from, to) in [
                (Vec2::new(-22.0, 0.0), Vec2::new(-6.0, 0.0)),
                (Vec2::new(6.0, 0.0), Vec2::new(22.0, 0.0)),
                (Vec2::new(0.0, -22.0), Vec2::new(0.0, -6.0)),
                (Vec2::new(0.0, 6.0), Vec2::new(0.0, 22.0)),
            ] {
                painter.line_segment([cursor + from, cursor + to], Stroke::new(2.0, accent));
            }
            painter.circle_filled(cursor, 2.0, accent);
            let badge = match (self.ctrl, self.shift, self.multi) {
                (true, true, true) => "CTRL+SHIFT+MULTI",
                (true, true, false) => "CTRL+SHIFT",
                (true, false, true) => "CTRL+MULTI",
                (false, true, true) => "SHIFT+MULTI",
                (true, false, false) => "CTRL",
                (false, true, false) => "SHIFT",
                (false, false, true) => "MULTI",
                (false, false, false) => "",
            };
            if !badge.is_empty() {
                painter.text(cursor + Vec2::new(20.0, 14.0), egui::Align2::LEFT_TOP, badge, egui::FontId::proportional(12.0), palette.accent);
            }
        }
    }

    /// The pie at the cursor while RIGHT's long press holds it: six slices clockwise from
    /// the top, the pointed one lit, SEARCH in the centre.
    /// The cursor magnifier: pad touch only (never a direct touch on the model), and
    /// only once the pad finger has stayed within 1 cm for the magnifier delay
    /// ([`Touchpad::update_magnifier`] decides), a bubble above the cursor shows
    /// the canvas around it at twice size. egui cannot sample the framebuffer, so the
    /// bubble is a screenshot crop, re-asked at most every 120 ms — a frame or two
    /// behind the cursor, islands and all, which is the honest limit of the route.
    fn draw_magnifier(&mut self, ctx: &egui::Context, painter: &egui::Painter, screen: Rect) {
        if !self.magnifier_on || !self.magnifier_shown || self.pad_fingers() == 0 {
            return;
        }
        let Some(cursor) = self.cursor else { return };
        // A landed screenshot becomes the bubble's texture, cropped around where the
        // cursor was when it was asked for (80 points across, drawn at 160).
        let landed = self.shot.lock().ok().and_then(|mut slot| slot.take());
        if let Some(image) = landed {
            let ppp = image.resolution()[0] as f32 / screen.width().max(1.0);
            let half = (40.0 * ppp).max(1.0);
            let centre = egui::pos2((self.shot_centre.x - screen.left()) * ppp, (self.shot_centre.y - screen.top()) * ppp);
            let x0 = (centre.x - half).clamp(0.0, image.resolution()[0] as f32) as usize;
            let y0 = (centre.y - half).clamp(0.0, image.resolution()[1] as f32) as usize;
            let x1 = (centre.x + half).clamp(0.0, image.resolution()[0] as f32) as usize;
            let y1 = (centre.y + half).clamp(0.0, image.resolution()[1] as f32) as usize;
            if x1 > x0 && y1 > y0 {
                let mut pixels = Vec::with_capacity((x1 - x0) * (y1 - y0));
                for y in y0..y1 {
                    let row = y * image.resolution()[0];
                    if let Some(slice) = image.pixels().get(row + x0..row + x1) {
                        pixels.extend_from_slice(slice);
                    }
                }
                if pixels.len() == (x1 - x0) * (y1 - y0) {
                    let crop = egui::ColorImage::new([x1 - x0, y1 - y0], pixels);
                    match &mut self.shot_texture {
                        Some(texture) => texture.set(crop, egui::TextureOptions::LINEAR),
                        None => self.shot_texture = Some(ctx.load_texture("sc_touchpad_magnifier", crop, egui::TextureOptions::LINEAR)),
                    }
                }
            }
        }
        let now = ctx.input(|i| i.time);
        if now - self.shot_requested >= 0.12 {
            self.shot_requested = now;
            self.shot_centre = cursor;
            let slot = Arc::clone(&self.shot);
            ctx.request_screenshot(move |image| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(image);
                }
            });
        }
        let Some(texture) = &self.shot_texture else { return };
        let size = Vec2::splat(160.0);
        let centre = magnifier_centre(cursor, screen, self.toolbar_bottom);
        let bubble = Rect::from_center_size(centre, size);
        painter.rect_filled(bubble, 18.0, Color32::from_rgba_unmultiplied(16, 20, 28, 235));
        painter.image(texture.id(), bubble.shrink(3.0), Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
        painter.rect_stroke(bubble, 18.0, Stroke::new(2.0, Color32::from_white_alpha(200)), egui::StrokeKind::Inside);
        let accent = ctx.global_style().visuals.selection.stroke.color;
        painter.line_segment([centre - Vec2::new(10.0, 0.0), centre + Vec2::new(10.0, 0.0)], Stroke::new(1.5, accent));
        painter.line_segment([centre - Vec2::new(0.0, 10.0), centre + Vec2::new(0.0, 10.0)], Stroke::new(1.5, accent));
    }

    /// The command picker: search filter, then every chord and app command,
    /// grouped, scrollable by dragging the list. Picking assigns the slot the
    /// picker was opened for, or runs the command outright.
    fn draw_picker(&self, painter: &egui::Painter, ctx: &egui::Context, screen: Rect) {
        let Some(picker) = &self.picker else { return };
        let palette = self.palette(ctx);
        let panel = self.picker_panel(screen);
        painter.rect_filled(panel, 16.0, palette.fill);
        painter.rect_stroke(panel, 16.0, Stroke::new(1.0, palette.edge), egui::StrokeKind::Inside);
        let title = match picker.slot {
            Some(slot) => format!("Assign macro {}", slot + 1),
            None => "Commands".to_string(),
        };
        painter.text(panel.left_top() + Vec2::new(16.0, 14.0), egui::Align2::LEFT_TOP, title, egui::FontId::proportional(16.0), palette.text);
        let close = egui::pos2(panel.right() - 26.0, panel.top() + 26.0);
        for (a, b) in [(Vec2::new(-7.0, -7.0), Vec2::new(7.0, 7.0)), (Vec2::new(7.0, -7.0), Vec2::new(-7.0, 7.0))] {
            painter.line_segment([close + a, close + b], Stroke::new(2.0, palette.text));
        }
        // The search box: typed text filters (the on-screen keyboard follows a
        // tapped field in the app; here the filter also narrows by group names).
        let search = Rect::from_min_size(egui::pos2(panel.left() + 16.0, panel.top() + 48.0), Vec2::new(panel.width() - 32.0, 44.0));
        painter.rect_filled(search, 10.0, palette.button);
        painter.rect_stroke(search, 10.0, Stroke::new(1.0, palette.edge), egui::StrokeKind::Inside);
        let shown = if picker.filter.is_empty() { "Search commands".to_string() } else { picker.filter.clone() };
        painter.text(
            search.left_center() + Vec2::new(12.0, 0.0),
            egui::Align2::LEFT_CENTER,
            shown,
            egui::FontId::proportional(14.0),
            if picker.filter.is_empty() { palette.muted } else { palette.text },
        );
        let entries = self.picker_entries();
        for (index, rect) in self.picker_rows(screen) {
            let Some((_, label, group)) = entries.get(usize::from(index)) else { continue };
            painter.rect_filled(rect, 8.0, palette.button);
            painter.rect_stroke(rect, 8.0, Stroke::new(1.0, palette.edge), egui::StrokeKind::Inside);
            painter.text(rect.left_center() + Vec2::new(12.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), palette.text);
            painter.text(
                rect.right_center() - Vec2::new(12.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                group,
                egui::FontId::proportional(11.0),
                palette.muted,
            );
        }
        if entries.is_empty() {
            painter.text(panel.center(), egui::Align2::CENTER_CENTER, "No command matches", egui::FontId::proportional(14.0), palette.muted);
        }
    }

    fn draw_pie(&self, painter: &egui::Painter, ctx: &egui::Context) {
        let Some(pie) = &self.pie else { return };
        let palette = self.palette(ctx);
        let accent = palette.accent;
        let step = std::f32::consts::TAU / PIE_SLICES.len() as f32;
        for (index, (label, action)) in PIE_SLICES.iter().enumerate() {
            let mid = -std::f32::consts::FRAC_PI_2 + index as f32 * step;
            let mut points = vec![pie.centre];
            for i in 0..=8 {
                let angle = mid - step / 2.0 + step * i as f32 / 8.0;
                points.push(pie.centre + Vec2::angled(angle) * PIE_R);
            }
            let lit = pie.selected == Some(index);
            // MULTI lit purple while multi-select is on, accent while pointed at.
            let fill = if lit {
                accent
            } else if *action == PieAction::Multi && self.multi {
                Color32::from_rgb(124, 92, 246)
            } else {
                palette.fill
            };
            painter.add(egui::Shape::convex_polygon(points, fill, Stroke::new(1.5, palette.edge)));
            painter.text(
                pie.centre + Vec2::angled(mid) * (PIE_R * 0.68),
                egui::Align2::CENTER_CENTER,
                *label,
                egui::FontId::proportional(13.0),
                palette.text,
            );
        }
        let centre_fill = if pie.selected.is_none() && !pie.left_centre { accent } else { palette.fill };
        painter.circle_filled(pie.centre, PIE_CENTRE, centre_fill);
        painter.circle_stroke(pie.centre, PIE_CENTRE, Stroke::new(1.5, palette.edge));
        painter.text(pie.centre, egui::Align2::CENTER_CENTER, "SEARCH", egui::FontId::proportional(11.0), palette.text);
    }

    /// The PAD toggle: a miniature of the pad island, with a green light while on.
    fn draw_toggle(&self, painter: &egui::Painter, ctx: &egui::Context, screen: Rect) {
        let palette = self.palette(ctx);
        let rect = self.toggle_rect(screen);
        painter.rect_filled(rect, 12.0, palette.fill);
        painter.rect_stroke(rect, 12.0, Stroke::new(1.0, palette.edge), egui::StrokeKind::Inside);
        let mut y = rect.top() + 12.0;
        while y < rect.bottom() - 6.0 {
            let mut x = rect.left() + 12.0;
            while x < rect.right() - 6.0 {
                painter.circle_filled(egui::pos2(x, y), 1.3, palette.muted);
                x += 14.0;
            }
            y += 14.0;
        }
        let ring = rect.center() + Vec2::new(-14.0, 0.0);
        painter.circle_stroke(ring, 8.0, Stroke::new(2.0, palette.text));
        painter.circle_filled(ring, 1.8, palette.text);
        painter.text(rect.center() + Vec2::new(4.0, 0.0), egui::Align2::LEFT_CENTER, "PAD", egui::FontId::proportional(14.0), palette.text);
        if self.enabled {
            painter.circle_filled(rect.right_top() + Vec2::new(-10.0, 10.0), 4.0, Color32::from_rgb(80, 220, 120));
        }
    }
}

/// Theme colours for the islands, already faded by the opacity setting.
struct Palette {
    fill: Color32,
    button: Color32,
    edge: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
}

/// `color` at `opacity` of its alpha.
fn fade(color: Color32, opacity: f32) -> Color32 {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * clamped_or(opacity, OPACITY_RANGE, 1.0)) as u8)
}

/// The magnifier bubble's centre: above the cursor, flipped below it when above would
/// cross the toolbar's bottom edge, and always inside the screen below that edge — the
/// bubble never covers the toolbar.
fn magnifier_centre(cursor: Pos2, screen: Rect, toolbar_bottom: f32) -> Pos2 {
    let half = 80.0;
    let top_limit = screen.top().max(toolbar_bottom) + half + 4.0;
    let above = cursor.y - 130.0;
    let y = if above >= top_limit { above } else { cursor.y + 130.0 };
    egui::pos2(
        cursor.x.clamp(screen.left() + half + 4.0, (screen.right() - half - 4.0).max(screen.left() + half + 4.0)),
        y.clamp(top_limit, (screen.bottom() - half - 4.0).max(top_limit)),
    )
}

/// `value` clamped to `range`, or `fallback` when it is not finite (a NaN would sail through
/// `clamp` untouched and poison every rect it touched).
fn clamped_or(value: f32, range: (f32, f32), fallback: f32) -> f32 {
    if value.is_finite() { value.clamp(range.0, range.1) } else { fallback }
}

/// A stored number, clamped to `range`; `None` when it does not read as a finite number.
fn parsed(value: &str, range: (f32, f32)) -> Option<f32> {
    value.trim().parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(range.0, range.1))
}

/// A stored flag, as [`Touchpad::settings`] writes it; `None` for anything else.
fn parsed_flag(value: &str) -> Option<bool> {
    match value.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// The stored button-island place: the outer `None` is unreadable (keep the default), the
/// inner one is `-`, beside the pad. A readable pair is clamped to 0..=1 per axis.
fn parsed_btn(value: &str) -> Option<Option<Vec2>> {
    let value = value.trim();
    if value == "-" {
        return Some(None);
    }
    let (x, y) = value.split_once(',')?;
    Some(Some(Vec2::new(parsed(x, (0.0, 1.0))?, parsed(y, (0.0, 1.0))?)))
}

/// The stored macro slots: `+`-joined (v3/v4) or comma-joined bare indices
/// (v2), laid over `defaults` so a short or partly unreadable list keeps the
/// rest. Always exactly as long as `defaults`.
fn parsed_slots(value: &str, defaults: Vec<MacroSlot>) -> Vec<MacroSlot> {
    let mut slots = defaults;
    let parts: Vec<&str> = if value.contains('+') { value.split('+').collect() } else { value.split(',').collect() };
    for (slot, part) in slots.iter_mut().zip(parts) {
        if let Some(parsed) = MacroSlot::decode(part) {
            *slot = parsed;
        }
    }
    slots
}

/// A legacy (v3 and older) twelve-slot board split into the recent row (its
/// top row) and the nine customizable slots below it.
fn split_board(value: &str, profile: usize) -> (Vec<MacroSlot>, Vec<MacroSlot>) {
    let board = parsed_slots(value, default_board(profile).into_iter().map(MacroSlot::Chord).collect());
    (board[..MAC_RECENT].to_vec(), board[MAC_RECENT..].to_vec())
}

/// A stored recent row: at most [`MAC_RECENT`] entries, no duplicates, no
/// empties; an unreadable or empty list keeps the profile's seed row.
fn parsed_recent(value: &str, profile: usize) -> Vec<MacroSlot> {
    let mut recent: Vec<MacroSlot> = Vec::new();
    for part in value.split('+') {
        if let Some(slot) = MacroSlot::decode(part)
            && slot != MacroSlot::Empty
            && !recent.contains(&slot)
        {
            recent.push(slot);
        }
        if recent.len() == MAC_RECENT {
            break;
        }
    }
    if recent.is_empty() { default_recent(profile) } else { recent }
}

/// Where a travel share puts an island of `size`'s top-left on this screen.
fn island_at(frac: Vec2, screen: Rect, size: Vec2) -> Pos2 {
    let travel = island_travel(screen, size);
    screen.min + Vec2::new(clamped_or(frac.x, (0.0, 1.0), 0.0) * travel.x, clamped_or(frac.y, (0.0, 1.0), 0.0) * travel.y)
}

/// The travel share of an island of `size`'s top-left at `at`, clamped to 0..=1 per axis.
fn island_frac_of(at: Pos2, screen: Rect, size: Vec2) -> Vec2 {
    let travel = island_travel(screen, size);
    let share = |value: f32, min: f32, span: f32| if span > 0.0 { clamped_or((value - min) / span, (0.0, 1.0), 0.0) } else { 0.0 };
    Vec2::new(share(at.x, screen.left(), travel.x), share(at.y, screen.top(), travel.y))
}

/// How far an island of `size`'s top-left can travel on this screen, per axis.
fn island_travel(screen: Rect, size: Vec2) -> Vec2 {
    Vec2::new((screen.width() - size.x).max(0.0), (screen.height() - size.y).max(0.0))
}

/// Where a button island of `size` dropped at `at` docks: each axis snaps to the edge gap when
/// within [`DOCK_SNAP`] of it, so corners dock on both axes.
fn docked(at: Pos2, screen: Rect, size: Vec2) -> Pos2 {
    let snap = |value: f32, low: f32, high: f32| {
        if value - low <= DOCK_SNAP {
            low
        } else if high - value <= DOCK_SNAP {
            high
        } else {
            value
        }
    };
    egui::pos2(snap(at.x, screen.left() + EDGE, screen.right() - EDGE - size.x), snap(at.y, screen.top() + EDGE, screen.bottom() - EDGE - size.y))
}

/// A mouse button event at `pos`, carrying `modifiers`.
fn button(pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers }
}

/// A wheel event of `delta` points in `phase`, carrying `modifiers`.
fn wheel(delta: Vec2, phase: TouchPhase, modifiers: Modifiers) -> Event {
    Event::MouseWheel { source: egui::MouseWheelSource::Unknown, unit: egui::MouseWheelUnit::Point, delta, modifiers, phase }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(800.0, 600.0));
    /// On the pad island (x 212..788, y 336..588 at the default size).
    const PAD: Pos2 = egui::pos2(500.0, 500.0);

    fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(id), phase, pos, force: None }
    }

    /// A finger down as egui-winit reports the first finger: touch, pointer move, primary press.
    fn down(id: u64, pos: Pos2) -> Vec<Event> {
        vec![touch(id, TouchPhase::Start, pos), Event::PointerMoved(pos), button(pos, PointerButton::Primary, true, Modifiers::NONE)]
    }

    /// And its lift: touch end, primary release, pointer gone.
    fn up(id: u64, pos: Pos2) -> Vec<Event> {
        vec![touch(id, TouchPhase::End, pos), button(pos, PointerButton::Primary, false, Modifiers::NONE), Event::PointerGone]
    }

    fn on() -> Touchpad {
        let mut pad = Touchpad::default();
        pad.process(&mut Vec::new(), SCREEN, 0.0);
        pad.set_enabled(true);
        pad.process(&mut Vec::new(), SCREEN, 0.0);
        pad
    }

    fn macro_row(pad: &Touchpad, role: Role) -> Pos2 {
        pad.macro_cells(pad.macro_island(SCREEN)).iter().find(|(r, _)| *r == role).map(|(_, rect)| rect.center()).unwrap_or_default()
    }

    fn chords(indices: &[u8]) -> Vec<MacroSlot> {
        indices.iter().map(|index| MacroSlot::Chord(*index)).collect()
    }

    fn key(key: egui::Key, modifiers: Modifiers) -> Vec<Event> {
        [true, false].into_iter().map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }).collect()
    }

    fn row(pad: &Touchpad, role: Role) -> Pos2 {
        Touchpad::btn_rows(pad.btn_island(SCREEN)).iter().find(|(r, _)| *r == role).map(|(_, rect)| rect.center()).unwrap_or_default()
    }

    /// Sliding on the pad moves the cursor by the gain and nothing of the finger reaches the
    /// app; a tap then clicks where the cursor is.
    #[test]
    fn slide_moves_the_cursor_and_tap_clicks_there() {
        let mut pad = on();
        assert_eq!(pad.cursor, Some(egui::pos2(400.0, 210.0)));
        let mut events = down(1, PAD);
        assert!(pad.process(&mut events, SCREEN, 1.0));
        assert!(events.is_empty(), "the finger's own events are eaten: {events:?}");
        assert_eq!(pad.batch_fingers(), [1]);
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(50.0, -25.0)), Event::PointerMoved(PAD + Vec2::new(50.0, -25.0))];
        pad.process(&mut events, SCREEN, 1.1);
        let cursor = egui::pos2(400.0, 210.0) + Vec2::new(50.0, -25.0) * pad.accel_gain(0.0);
        assert_eq!(events, vec![Event::PointerMoved(cursor)]);
        let mut events = up(1, PAD + Vec2::new(50.0, -25.0));
        pad.process(&mut events, SCREEN, 1.2);
        assert!(events.is_empty(), "a slide is not a tap: {events:?}");
        // A tap clicks at the cursor, and the pointer stays there (no PointerGone).
        let mut events = down(2, PAD);
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = up(2, PAD);
        pad.process(&mut events, SCREEN, 2.1);
        assert_eq!(
            events,
            vec![
                Event::PointerMoved(cursor),
                button(cursor, PointerButton::Primary, true, Modifiers::NONE),
                button(cursor, PointerButton::Primary, false, Modifiers::NONE)
            ]
        );
    }

    /// Two fingers tapped on the pad right-click at the cursor; slid, they scroll instead.
    #[test]
    fn two_fingers_right_click_or_scroll() {
        let mut pad = on();
        let cursor = egui::pos2(400.0, 210.0);
        let mut events = down(1, PAD);
        events.push(touch(2, TouchPhase::Start, PAD + Vec2::new(60.0, 0.0)));
        pad.process(&mut events, SCREEN, 1.0);
        assert!(events.is_empty());
        let mut events = up(1, PAD);
        events.insert(0, touch(2, TouchPhase::End, PAD + Vec2::new(60.0, 0.0)));
        pad.process(&mut events, SCREEN, 1.2);
        assert_eq!(
            events,
            vec![
                Event::PointerMoved(cursor),
                button(cursor, PointerButton::Secondary, true, Modifiers::NONE),
                button(cursor, PointerButton::Secondary, false, Modifiers::NONE)
            ]
        );
        // Slid down together: a scroll, no click.
        let mut events = down(3, PAD);
        events.push(touch(4, TouchPhase::Start, PAD + Vec2::new(60.0, 0.0)));
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = vec![touch(3, TouchPhase::Move, PAD + Vec2::new(0.0, 40.0)), touch(4, TouchPhase::Move, PAD + Vec2::new(60.0, 40.0))];
        pad.process(&mut events, SCREEN, 2.1);
        assert_eq!(
            events,
            vec![
                wheel(Vec2::ZERO, TouchPhase::Start, Modifiers::NONE),
                wheel(Vec2::new(0.0, 20.0), TouchPhase::Move, Modifiers::NONE),
                wheel(Vec2::new(0.0, 20.0), TouchPhase::Move, Modifiers::NONE)
            ]
        );
        let mut events = up(3, PAD + Vec2::new(0.0, 40.0));
        events.insert(0, touch(4, TouchPhase::End, PAD + Vec2::new(60.0, 40.0)));
        pad.process(&mut events, SCREEN, 2.2);
        assert_eq!(events, vec![wheel(Vec2::ZERO, TouchPhase::End, Modifiers::NONE)]);
    }

    /// Double-tap and slide drags at the cursor: press on the slide, release on the lift.
    #[test]
    fn double_tap_drag() {
        let mut pad = on();
        let cursor = egui::pos2(400.0, 210.0);
        let mut events = down(1, PAD);
        pad.process(&mut events, SCREEN, 1.0);
        let mut events = up(1, PAD);
        pad.process(&mut events, SCREEN, 1.1);
        assert_eq!(events.len(), 3, "the first tap clicks");
        let mut events = down(2, PAD);
        pad.process(&mut events, SCREEN, 1.3);
        let mut events = vec![touch(2, TouchPhase::Move, PAD + Vec2::new(30.0, 0.0))];
        pad.process(&mut events, SCREEN, 1.4);
        let dragged = cursor + Vec2::new(30.0, 0.0) * pad.accel_gain(0.0);
        assert_eq!(
            events,
            vec![Event::PointerMoved(cursor), button(cursor, PointerButton::Primary, true, Modifiers::NONE), Event::PointerMoved(dragged)]
        );
        let mut events = up(2, PAD + Vec2::new(30.0, 0.0));
        pad.process(&mut events, SCREEN, 1.6);
        assert_eq!(events, vec![button(dragged, PointerButton::Primary, false, Modifiers::NONE)]);
    }

    /// LEFT held while the pad slides is a drag from empty space too: the press goes out where
    /// the cursor is, the slide moves it, LEFT's lift releases; the pad finger's own lift after
    /// that clicks nothing. RIGHT presses and releases the secondary button at the cursor.
    #[test]
    fn bal_hold_and_slide_drags_and_jobb_right_clicks() {
        let mut pad = on();
        let cursor = egui::pos2(400.0, 210.0);
        let bal = row(&pad, Role::Bal);
        let mut events = down(1, bal);
        pad.process(&mut events, SCREEN, 1.0);
        assert_eq!(events, vec![Event::PointerMoved(cursor), button(cursor, PointerButton::Primary, true, Modifiers::NONE)]);
        let mut events = vec![touch(2, TouchPhase::Start, PAD), touch(2, TouchPhase::Move, PAD + Vec2::new(40.0, 10.0))];
        pad.process(&mut events, SCREEN, 1.1);
        let dragged = cursor + Vec2::new(40.0, 10.0) * pad.accel_gain(0.0);
        assert_eq!(events, vec![Event::PointerMoved(dragged)]);
        let mut events = vec![touch(1, TouchPhase::End, bal)];
        pad.process(&mut events, SCREEN, 1.2);
        assert_eq!(events, vec![button(dragged, PointerButton::Primary, false, Modifiers::NONE)]);
        let mut events = vec![touch(2, TouchPhase::End, PAD + Vec2::new(40.0, 10.0))];
        pad.process(&mut events, SCREEN, 1.25);
        assert!(events.is_empty(), "the pad lift after LEFT clicks nothing: {events:?}");
        let jobb = row(&pad, Role::Jobb);
        let mut events = vec![touch(3, TouchPhase::Start, jobb)];
        pad.process(&mut events, SCREEN, 2.0);
        assert!(events.is_empty(), "RIGHT's press waits for the gesture: {events:?}");
        let mut events = vec![touch(3, TouchPhase::End, jobb)];
        pad.process(&mut events, SCREEN, 2.1);
        assert_eq!(
            events,
            vec![
                Event::PointerMoved(dragged),
                button(dragged, PointerButton::Secondary, true, Modifiers::NONE),
                button(dragged, PointerButton::Secondary, false, Modifiers::NONE)
            ]
        );
    }

    /// CTRL latches: the next pad tap clicks with the modifier, and switching the pad off
    /// unlatches it.
    #[test]
    fn ctrl_latches_and_goes_off_with_the_pad() {
        let mut pad = on();
        let ctrl_at = row(&pad, Role::Ctrl);
        let mods = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let mut events = vec![touch(1, TouchPhase::Start, ctrl_at), touch(1, TouchPhase::End, ctrl_at)];
        pad.process(&mut events, SCREEN, 1.0);
        assert_eq!(events, vec![Event::ModifiersChanged(mods)], "the touches are eaten, the latch goes out");
        assert_eq!(pad.modifiers(), mods);
        let mut events = down(2, PAD);
        pad.process(&mut events, SCREEN, 1.2);
        let mut events = up(2, PAD);
        pad.process(&mut events, SCREEN, 1.3);
        let cursor = egui::pos2(400.0, 210.0);
        assert_eq!(
            events,
            vec![
                Event::PointerMoved(cursor),
                button(cursor, PointerButton::Primary, true, mods),
                button(cursor, PointerButton::Primary, false, mods),
                Event::ModifiersChanged(mods)
            ]
        );
        pad.set_enabled(false);
        assert_eq!(pad.modifiers(), Modifiers::NONE);
        // The next frame clears egui's frame modifiers, and the one after sends nothing.
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 1.4);
        assert!(events.contains(&Event::ModifiersChanged(Modifiers::NONE)), "{events:?}");
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 1.5);
        assert!(!events.iter().any(|e| matches!(e, Event::ModifiersChanged(_))), "{events:?}");
    }

    /// The resize handles clamp to their ranges, and the width cap keeps the islands' gaps.
    #[test]
    fn resize_handles_clamp() {
        let mut pad = on();
        let pad_rect = pad.pad(SCREEN);
        let top = egui::pos2(pad_rect.center().x, pad_rect.top());
        let mut events = vec![
            touch(1, TouchPhase::Start, top),
            touch(1, TouchPhase::Move, egui::pos2(top.x, -500.0)),
            touch(1, TouchPhase::End, egui::pos2(top.x, -500.0)),
        ];
        pad.process(&mut events, SCREEN, 1.0);
        assert_eq!(pad.pad_height, PAD_HEIGHT_RANGE.1);
        let pad_rect = pad.pad(SCREEN);
        let left = egui::pos2(pad_rect.left(), pad_rect.center().y);
        let mut events = vec![
            touch(2, TouchPhase::Start, left),
            touch(2, TouchPhase::Move, egui::pos2(-500.0, left.y)),
            touch(2, TouchPhase::End, egui::pos2(-500.0, left.y)),
        ];
        pad.process(&mut events, SCREEN, 1.2);
        assert_eq!(pad.pad_width, PAD_WIDTH_RANGE.1);
        // Even at 100% the island keeps room for the button island and the gaps.
        assert!(pad.pad(SCREEN).left() >= EDGE + BTN_W + GAP);
        // The size is kept across toggles.
        pad.set_enabled(false);
        pad.set_enabled(true);
        assert_eq!(pad.pad_height, PAD_HEIGHT_RANGE.1);
    }

    /// The grip moves the button island, releasing near an edge docks it, and a double-tap on
    /// the grip puts it back beside the pad.
    #[test]
    fn grip_moves_docks_and_resets() {
        let mut pad = on();
        let home = pad.btn_island(SCREEN).min;
        let grip = row(&pad, Role::Grip);
        let target = egui::pos2(SCREEN.right() - 60.0, 200.0);
        let mut events = vec![touch(1, TouchPhase::Start, grip), touch(1, TouchPhase::Move, target), touch(1, TouchPhase::End, target)];
        pad.process(&mut events, SCREEN, 1.0);
        let island = pad.btn_island(SCREEN);
        assert_eq!(island.right(), SCREEN.right() - EDGE, "docked to the right edge");
        // Double-tap the grip: back home.
        let grip = row(&pad, Role::Grip);
        for (id, at) in [(2, 2.0), (3, 2.2)] {
            let mut events = vec![touch(id, TouchPhase::Start, grip), touch(id, TouchPhase::End, grip)];
            pad.process(&mut events, SCREEN, at);
        }
        assert_eq!(pad.btn_island(SCREEN).min, home);
    }

    /// The chip opens the sensitivity slider; touching it sets the gain, the chip hides it
    /// again, and the gain is kept across toggles.
    #[test]
    fn sensitivity_slider_opens_sets_and_hides() {
        let mut pad = on();
        let chip = pad.chip_rect(SCREEN).center();
        let mut events = vec![touch(1, TouchPhase::Start, chip), touch(1, TouchPhase::End, chip)];
        pad.process(&mut events, SCREEN, 1.0);
        assert!(pad.sens_open);
        let (_, track) = pad.sens_panel(SCREEN);
        let at = egui::pos2(track.right(), track.center().y);
        let mut events = vec![touch(2, TouchPhase::Start, at), touch(2, TouchPhase::End, at)];
        pad.process(&mut events, SCREEN, 1.2);
        assert_eq!(pad.gain, GAIN_RANGE.1);
        let mut events = vec![touch(3, TouchPhase::Start, chip), touch(3, TouchPhase::End, chip)];
        pad.process(&mut events, SCREEN, 1.4);
        assert!(!pad.sens_open);
        pad.set_enabled(false);
        pad.set_enabled(true);
        assert_eq!(pad.gain, GAIN_RANGE.1);
        assert!(!pad.sens_open, "the hidden state is kept across toggles");
    }

    /// The hint's × dismisses it; after that the corner is pad again.
    #[test]
    fn hint_closes_and_stays_closed() {
        let mut pad = on();
        let close = pad.hint_close(SCREEN).center();
        let mut events = vec![touch(1, TouchPhase::Start, close), touch(1, TouchPhase::End, close)];
        pad.process(&mut events, SCREEN, 1.0);
        assert!(events.is_empty());
        assert!(pad.hint_dismissed);
        pad.set_enabled(false);
        pad.set_enabled(true);
        assert!(pad.hint_dismissed);
        assert_eq!(pad.role_at(SCREEN, close), Some(Role::Pad));
    }

    /// Off, or outside the islands, touches pass through untouched; turning off mid-drag
    /// releases. The toggle tap turns the pad on and off.
    #[test]
    fn off_and_outside_pass_through() {
        let mut pad = Touchpad::default();
        let mut events = down(1, PAD);
        assert!(!pad.process(&mut events, SCREEN, 0.0));
        assert_eq!(events.len(), 3);
        let mut events = up(1, PAD);
        pad.process(&mut events, SCREEN, 0.1);
        assert_eq!(events.len(), 3);
        // The toggle tap switches it on; its own events are eaten.
        let toggle = pad.toggle_rect(SCREEN).center();
        let mut events = vec![touch(2, TouchPhase::Start, toggle), touch(2, TouchPhase::End, toggle)];
        pad.process(&mut events, SCREEN, 0.2);
        assert!(pad.enabled);
        // egui-winit's trailing pointer-gone for the toggle finger is eaten too.
        let mut events = vec![Event::PointerGone];
        pad.process(&mut events, SCREEN, 0.25);
        assert_eq!(events.len(), 1, "only the cursor's PointerMoved from switching on: {events:?}");
        // On, but the finger lands above the islands: the app's own touch.
        let above = egui::pos2(400.0, 100.0);
        let mut events = down(3, above);
        assert!(!pad.process(&mut events, SCREEN, 1.0));
        assert_eq!(events.len(), 3);
        let mut events = up(3, above);
        pad.process(&mut events, SCREEN, 1.1);
        assert_eq!(events.len(), 3);
        // Turning off while a LEFT drag is held lets go and drops the pointer.
        let bal = row(&pad, Role::Bal);
        let mut events = vec![touch(4, TouchPhase::Start, bal)];
        pad.process(&mut events, SCREEN, 2.0);
        pad.set_enabled(false);
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 2.1);
        assert!(matches!(events.as_slice(), [Event::PointerButton { pressed: false, .. }, Event::PointerGone]), "{events:?}");
    }

    /// The cursor stays on the screen however far the finger slides.
    #[test]
    fn the_cursor_is_clamped() {
        let mut pad = on();
        let mut events = down(1, PAD);
        pad.process(&mut events, SCREEN, 1.0);
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(5000.0, -5000.0))];
        pad.process(&mut events, SCREEN, 1.1);
        assert_eq!(events, vec![Event::PointerMoved(egui::pos2(800.0, 0.0))]);
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    /// Every setting round-trips through the stored string; the pad being on, the latched
    /// modifiers and the cursor do not — a restored pad starts off, unlatched, unplaced.
    #[test]
    fn settings_round_trip() {
        // Pinned: renaming the key would orphan every stored setting.
        assert_eq!(STORAGE_KEY, "android_touchpad");
        let mut pad = on();
        pad.pad_height = 0.5;
        pad.pad_width = 0.8;
        pad.gain = 2.0;
        pad.sens_open = true;
        pad.hint_dismissed = true;
        pad.btn_frac = Some(Vec2::new(0.25, 0.75));
        pad.macro_shown = false;
        pad.macro_frac = Some(Vec2::new(0.1, 0.2));
        pad.macros[0][..4].clone_from_slice(&chords(&[4, 5, 6, 12]));
        pad.opacity = 0.6;
        pad.attached = true;
        pad.macro_expanded = true;
        pad.laptop = true;
        pad.split = 0.6;
        pad.ctrl = true;
        pad.shift = true;
        let mut restored = Touchpad::default();
        restored.restore_settings(&pad.settings());
        assert!(near(restored.pad_height, 0.5), "{}", restored.pad_height);
        assert!(near(restored.pad_width, 0.8), "{}", restored.pad_width);
        assert!(near(restored.gain, 2.0), "{}", restored.gain);
        assert!(restored.sens_open);
        assert!(restored.hint_dismissed);
        let frac = restored.btn_frac.unwrap_or_default();
        assert!(near(frac.x, 0.25) && near(frac.y, 0.75), "{frac:?}");
        assert!(!restored.macro_shown && restored.laptop);
        assert_eq!(&restored.macros[0][..4], chords(&[4, 5, 6, 12]).as_slice());
        assert!(near(restored.opacity, 0.6) && restored.attached && restored.macro_expanded);
        assert!(near(restored.split, 0.6), "{}", restored.split);
        let frac = restored.macro_frac.unwrap_or_default();
        assert!(near(frac.x, 0.1) && near(frac.y, 0.2), "{frac:?}");
        assert!(!restored.enabled && !restored.ctrl && !restored.shift);
        assert_eq!(restored.cursor, None);
        // Beside the pad (never moved) round-trips as beside the pad.
        let mut restored = Touchpad::default();
        restored.restore_settings(&Touchpad::default().settings());
        assert_eq!(restored.btn_frac, None);
        assert!(near(restored.pad_height, PAD_HEIGHT) && near(restored.gain, DEFAULT_GAIN));
        // A v1 string from the previous build reads, with the new fields at their defaults.
        let mut restored = Touchpad::default();
        restored.restore_settings("v1;ph=0.5;pw=0.8;gain=2.0;sens=1;hint=1;btn=0.25,0.75");
        assert!(near(restored.pad_height, 0.5) && near(restored.gain, 2.0) && restored.hint_dismissed);
        assert!(restored.macro_shown && !restored.laptop);
        assert_eq!(restored.recents[0], chords(&[0, 1, 2]), "the old top row seeds the recent row");
        assert_eq!(&restored.macros[0][..4], chords(&[3, 5, 6, 7]).as_slice(), "the nine below are customizable");
    }

    /// Corrupt, empty, unknown-version and partial stored strings never panic: unreadable
    /// fields fall back to their defaults one by one, readable ones still land.
    #[test]
    fn corrupt_settings_fall_back_per_field() {
        for stored in ["", "garbage", "v1", "v9;ph=0.5;pw=0.8;gain=2.0;sens=1;hint=1;btn=0.5,0.5", ";;;;", "v1;ph"] {
            let mut pad = Touchpad::default();
            pad.restore_settings(stored);
            assert!(near(pad.pad_height, PAD_HEIGHT), "{stored:?} -> {}", pad.pad_height);
            assert!(near(pad.pad_width, PAD_WIDTH), "{stored:?} -> {}", pad.pad_width);
            assert!(near(pad.gain, DEFAULT_GAIN), "{stored:?} -> {}", pad.gain);
            assert!(!pad.sens_open && !pad.hint_dismissed && pad.btn_frac.is_none(), "{stored:?}");
        }
        // One bad field does not take the good ones down with it, and NaN/inf are not numbers.
        let mut pad = Touchpad::default();
        pad.restore_settings("v1;ph=banana;pw=0.8;gain=NaN;sens=yes;hint=1;btn=left,top;extra=9");
        assert!(near(pad.pad_height, PAD_HEIGHT));
        assert!(near(pad.pad_width, 0.8));
        assert!(near(pad.gain, DEFAULT_GAIN));
        assert!(!pad.sens_open);
        assert!(pad.hint_dismissed);
        assert_eq!(pad.btn_frac, None);
        let mut pad = Touchpad::default();
        pad.restore_settings("v1;ph=inf;gain=-inf;btn=0.5");
        assert!(near(pad.pad_height, PAD_HEIGHT) && near(pad.gain, DEFAULT_GAIN) && pad.btn_frac.is_none());
    }

    /// Stored numbers outside their ranges are clamped, not trusted.
    #[test]
    fn out_of_range_settings_are_clamped() {
        let mut pad = Touchpad::default();
        pad.restore_settings("v1;ph=99;pw=-3;gain=100;sens=1;hint=0;btn=2,-1");
        assert_eq!(pad.pad_height, PAD_HEIGHT_RANGE.1);
        assert_eq!(pad.pad_width, PAD_WIDTH_RANGE.0);
        assert_eq!(pad.gain, GAIN_RANGE.1);
        assert_eq!(pad.btn_frac, Some(Vec2::new(1.0, 0.0)));
        let mut pad = Touchpad::default();
        pad.restore_settings("v1;ph=0;pw=99;gain=0");
        assert_eq!(pad.pad_height, PAD_HEIGHT_RANGE.0);
        assert_eq!(pad.pad_width, PAD_WIDTH_RANGE.1);
        assert_eq!(pad.gain, GAIN_RANGE.0);
    }

    /// The button island's stored share lands in the same relative place on a different-sized
    /// screen (a fold, a rotation, the 65% interface scale), and even a corner share stays
    /// fully on a much smaller screen.
    #[test]
    fn button_island_share_survives_screen_changes() {
        let pad = Touchpad { btn_frac: Some(Vec2::new(0.25, 0.5)), ..Touchpad::default() };
        let stored = pad.settings();
        let share_of = |pad: &Touchpad, screen: Rect| {
            let island = pad.btn_island(screen);
            let travel = island_travel(screen, Touchpad::btn_size());
            Vec2::new((island.left() - screen.left()) / travel.x, (island.top() - screen.top()) / travel.y)
        };
        let mut restored = Touchpad::default();
        restored.restore_settings(&stored);
        for screen in [
            SCREEN,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1600.0, 1200.0)),
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(600.0, 800.0)),
        ] {
            let share = share_of(&restored, screen);
            assert!(near(share.x, 0.25) && near(share.y, 0.5), "{screen:?} -> {share:?}");
        }
        // The far corner on a much smaller screen: flush with the edges, never past them.
        let small = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(240.0, 360.0));
        let mut corner = Touchpad::default();
        corner.restore_settings("v1;btn=1,1");
        let island = corner.btn_island(small);
        assert_eq!(island.right(), small.right());
        assert_eq!(island.bottom(), small.bottom());
        assert!(island.left() >= small.left() && island.top() >= small.top(), "{island:?}");
        // And the near corner, and beside-the-pad, are fully on that small screen too.
        for stored in ["v1;btn=0,0", "v1;btn=-"] {
            let mut pad = Touchpad::default();
            pad.restore_settings(stored);
            let island = pad.btn_island(small);
            assert!(
                island.left() >= small.left() && island.top() >= small.top() && island.right() <= small.right() && island.bottom() <= small.bottom(),
                "{stored} -> {island:?}"
            );
        }
    }
    /// A macro tap sends its chord exactly (a latched SHIFT does not leak in), a long press
    /// cycles the slot without firing, and the × hides the island until the chip returns it.
    #[test]
    fn macros_fire_cycle_and_hide() {
        let mut pad = on();
        pad.shift = true;
        let slot0 = macro_row(&pad, Role::Macro(0));
        let mut events = vec![touch(1, TouchPhase::Start, slot0), touch(1, TouchPhase::End, slot0)];
        pad.process(&mut events, SCREEN, 1.0);
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let mut expected = key(egui::Key::Z, ctrl);
        expected.push(Event::ModifiersChanged(Modifiers { shift: true, ..Modifiers::NONE }));
        assert_eq!(events, expected, "UNDO is Ctrl+Z even with SHIFT latched");
        assert_eq!(pad.take_haptics(), [Haptic::Tap]);
        pad.shift = false;
        pad.process(&mut Vec::new(), SCREEN, 1.1);
        // The top row is the fixed recent row: holding it opens nothing and
        // its lift fires nothing.
        let mut events = vec![touch(2, TouchPhase::Start, slot0)];
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 2.0 + MACRO_HOLD + 0.05);
        assert!(events.is_empty(), "{events:?}");
        assert!(pad.picker.is_none(), "the recent row is not customizable");
        let mut events = vec![touch(2, TouchPhase::End, slot0)];
        pad.process(&mut events, SCREEN, 2.7);
        assert!(events.is_empty(), "the held lift fires nothing: {events:?}");
        // Long press on a customizable slot (the row below) opens the picker.
        let custom0 = macro_row(&pad, Role::Macro(3));
        let mut events = vec![touch(6, TouchPhase::Start, custom0)];
        pad.process(&mut events, SCREEN, 2.75);
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 2.75 + MACRO_HOLD + 0.05);
        assert!(pad.picker.is_some(), "the picker opens for the held slot");
        let mut events = vec![touch(6, TouchPhase::End, custom0)];
        pad.process(&mut events, SCREEN, 3.35);
        assert!(events.is_empty(), "the held lift fires nothing: {events:?}");
        // Pick REDO (the catalogue's second row) for the slot.
        let row = pad.picker_rows(SCREEN).into_iter().find(|(index, _)| *index == 1).map(|(_, rect)| rect.center()).unwrap_or_default();
        let mut events = vec![touch(5, TouchPhase::Start, row), touch(5, TouchPhase::End, row)];
        pad.process(&mut events, SCREEN, 3.4);
        assert!(pad.picker.is_none());
        assert_eq!(pad.macros[0][0], MacroSlot::Chord(1), "REDO assigned from the picker");
        // The × hides, the chip brings it back.
        let close = macro_row(&pad, Role::MacroClose);
        let mut events = vec![touch(3, TouchPhase::Start, close), touch(3, TouchPhase::End, close)];
        pad.process(&mut events, SCREEN, 3.6);
        assert!(!pad.macro_shown);
        let chip = pad.macro_chip_rect(SCREEN).center();
        let mut events = vec![touch(4, TouchPhase::Start, chip), touch(4, TouchPhase::End, chip)];
        pad.process(&mut events, SCREEN, 3.8);
        assert!(pad.macro_shown);
    }

    /// RIGHT held still opens the pie with no right-click sent; sliding to a slice and
    /// lifting runs it, lifting in the centre runs SEARCH, and going out and back cancels.
    #[test]
    fn jobb_hold_opens_the_pie() {
        let mut pad = on();
        let jobb = row(&pad, Role::Jobb);
        let mut events = vec![touch(1, TouchPhase::Start, jobb)];
        pad.process(&mut events, SCREEN, 1.0);
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 1.0 + PIE_HOLD + 0.05);
        assert!(pad.pie.is_some());
        assert!(!events.iter().any(|e| matches!(e, Event::PointerButton { .. })), "no right-click under the pie: {events:?}");
        assert_eq!(pad.take_haptics(), [Haptic::Pie]);
        // Slide down (TRIM is the bottom slice) and lift: T goes out.
        let mut events = vec![touch(1, TouchPhase::Move, jobb + Vec2::new(0.0, 60.0))];
        pad.process(&mut events, SCREEN, 1.6);
        assert_eq!(pad.pie.as_ref().and_then(|pie| pie.selected), Some(3));
        let mut events = vec![touch(1, TouchPhase::End, jobb + Vec2::new(0.0, 60.0))];
        pad.process(&mut events, SCREEN, 1.7);
        assert_eq!(events, key(egui::Key::T, Modifiers::NONE));
        assert!(pad.pie.is_none());
        // Centre lift: SEARCH.
        let mut events = vec![touch(2, TouchPhase::Start, jobb)];
        pad.process(&mut events, SCREEN, 2.0);
        pad.process(&mut Vec::new(), SCREEN, 2.0 + PIE_HOLD + 0.05);
        let mut events = vec![touch(2, TouchPhase::End, jobb)];
        pad.process(&mut events, SCREEN, 2.6);
        assert_eq!(events, key(egui::Key::S, Modifiers::NONE));
        // Out and back to the centre: cancel, nothing sent.
        let mut events = vec![touch(3, TouchPhase::Start, jobb)];
        pad.process(&mut events, SCREEN, 3.0);
        pad.process(&mut Vec::new(), SCREEN, 3.0 + PIE_HOLD + 0.05);
        let mut events = vec![touch(3, TouchPhase::Move, jobb + Vec2::new(60.0, 0.0)), touch(3, TouchPhase::Move, jobb)];
        pad.process(&mut events, SCREEN, 3.6);
        let mut events = vec![touch(3, TouchPhase::End, jobb)];
        pad.process(&mut events, SCREEN, 3.7);
        assert!(events.is_empty(), "{events:?}");
        // Sliding RIGHT before the hold is a right-drag instead.
        let mut events = vec![touch(4, TouchPhase::Start, jobb), touch(4, TouchPhase::Move, jobb + Vec2::new(40.0, 0.0))];
        pad.process(&mut events, SCREEN, 4.0);
        assert!(pad.jobb_held && pad.pie.is_none());
        assert!(events.iter().any(|e| matches!(e, Event::PointerButton { button: PointerButton::Secondary, pressed: true, .. })));
    }

    /// A real finger's centroid drifts while it settles: past the tap slop, within the
    /// hold slop. That drift must not kill the hold — on device it did, and neither the
    /// pie nor a macro cycle ever fired. No intermediate frames either: the wake the
    /// caller schedules from `hold_repaint_delay` is the frame that fires the hold.
    #[test]
    fn a_drifting_finger_still_holds() {
        let mut pad = on();
        let jobb = row(&pad, Role::Jobb);
        let drift = Vec2::new(18.0, 10.0);
        assert!(drift.length() > TAP_SLOP && drift.length() <= HOLD_SLOP);
        let mut events = vec![touch(1, TouchPhase::Start, jobb), touch(1, TouchPhase::Move, jobb + drift)];
        pad.process(&mut events, SCREEN, 1.0);
        assert!(!pad.jobb_held && pad.pie.is_none(), "drift is not a right-drag: {events:?}");
        let delay = pad.hold_repaint_delay(1.0).expect("a wake is due for the pie");
        assert!(near(delay, PIE_HOLD as f32), "{delay}");
        // The scheduled wake is the next frame: one process call, after the hold.
        pad.process(&mut Vec::new(), SCREEN, 1.0 + f64::from(delay) + 0.01);
        assert!(pad.pie.is_some(), "the pie opens under a drifting finger");
        assert_eq!(pad.take_haptics(), [Haptic::Pie]);
        assert!(pad.hold_repaint_delay(1.5).is_none(), "no wake once the pie is open");
        let mut events = vec![touch(1, TouchPhase::End, jobb + drift)];
        pad.process(&mut events, SCREEN, 1.6);
        assert_eq!(events, key(egui::Key::S, Modifiers::NONE), "centre lift still runs SEARCH");
        pad.take_haptics();
        // The same drift on a customizable macro slot opens its picker
        // instead of firing or doing nothing.
        let slot0 = macro_row(&pad, Role::Macro(3));
        let mut events = vec![touch(2, TouchPhase::Start, slot0), touch(2, TouchPhase::Move, slot0 + drift)];
        pad.process(&mut events, SCREEN, 2.0);
        let delay = pad.hold_repaint_delay(2.0).expect("a wake is due for the cycle");
        assert!(near(delay, MACRO_HOLD as f32), "{delay}");
        pad.process(&mut Vec::new(), SCREEN, 2.0 + f64::from(delay) + 0.01);
        assert!(pad.picker.is_some(), "the picker opened under a drifting finger");
        assert_eq!(pad.take_haptics(), [Haptic::Latch]);
        let mut events = vec![touch(2, TouchPhase::End, slot0 + drift)];
        pad.process(&mut events, SCREEN, 2.7);
        assert!(events.is_empty(), "the cycling lift fires nothing: {events:?}");
        pad.picker = None;
        // A finger that strayed past the hold slop asks for no wake: its hold is dead.
        let mut events = vec![touch(3, TouchPhase::Start, slot0), touch(3, TouchPhase::Move, slot0 + Vec2::new(60.0, 0.0))];
        pad.process(&mut events, SCREEN, 3.0);
        assert!(pad.hold_repaint_delay(3.0).is_none());
        pad.process(&mut Vec::new(), SCREEN, 3.0 + MACRO_HOLD + 0.05);
        assert!(pad.picker.is_none(), "a slid-off finger does not open the picker");
    }

    /// The MACRO chip opens and closes the board; docked, it sits fixed to its side.
    /// The dock and the open state persist. Profiles: Auto follows the app's mode,
    /// each profile keeps its own slots, and both persist.
    #[test]
    fn macro_chip_toggles_the_docked_board_and_profiles_switch() {
        let mut pad = on();
        pad.macro_shown = false;
        pad.macro_dock = Dock::Left;
        let chip = pad.macro_chip_rect(SCREEN).center();
        let tap_chip = |pad: &mut Touchpad, id: u64, now: f64| {
            let mut events = vec![touch(id, TouchPhase::Start, chip), touch(id, TouchPhase::End, chip)];
            pad.process(&mut events, SCREEN, now);
        };
        tap_chip(&mut pad, 1, 1.0);
        assert!(pad.macro_shown && pad.macro_dock == Dock::Left);
        assert!(near(pad.macro_island(SCREEN).left(), SCREEN.left() + EDGE));
        tap_chip(&mut pad, 2, 2.0);
        assert!(!pad.macro_shown && pad.macro_dock == Dock::Left, "the dock side is remembered");
        pad.macro_dock = Dock::Right;
        tap_chip(&mut pad, 3, 3.0);
        assert!(pad.macro_shown && near(pad.macro_island(SCREEN).right(), SCREEN.right() - EDGE));
        // Profiles: Auto follows the mode, slots are per profile.
        assert_eq!(pad.profile, 0);
        pad.set_profile(true);
        assert_eq!(pad.profile, 1, "a sketch being edited selects the sketch profile");
        assert_eq!(pad.recents[1], chords(&[9, 10, 11]), "sketch recent seed: LINE CIRCLE RECT");
        assert_eq!(&pad.macros[1][..4], chords(&[5, 6, 2, 0]).as_slice(), "sketch customizable defaults");
        pad.macros[1][0] = MacroSlot::Chord(7);
        pad.set_profile(false);
        assert_eq!(pad.profile, 0);
        assert_eq!(pad.recents[0], chords(&[0, 1, 2]), "model recent row untouched");
        assert_eq!(&pad.macros[0][..4], chords(&[3, 5, 6, 7]).as_slice(), "model slots untouched");
        let mut restored = Touchpad::default();
        restored.restore_settings(&pad.settings());
        assert!(restored.macro_shown && restored.macro_dock == Dock::Right, "dock and open state persist");
        assert_eq!(restored.macros[1][0], MacroSlot::Chord(7), "sketch slots persist");
        assert!(restored.profile_auto && restored.magnifier_on);
    }

    /// The settings button on the pad's edge asks the host for Preferences
    /// at the Touchpad section (no Ctrl+Comma, which lands on General); the
    /// touchpad settings themselves live there and persist through the
    /// setters the Pen & Touch page drives.
    #[test]
    fn settings_edge_opens_preferences_and_settings_persist() {
        let mut pad = on();
        let edge = pad.settings_edge_rect(SCREEN).center();
        let mut events = vec![touch(1, TouchPhase::Start, edge), touch(1, TouchPhase::End, edge)];
        pad.process(&mut events, SCREEN, 1.0);
        assert!(events.is_empty(), "the edge button sends no key events: {events:?}");
        assert!(pad.take_open_settings(), "the edge button asks for the Touchpad section");
        assert!(!pad.take_open_settings(), "the request is drained once");
        pad.set_opacity(0.45);
        pad.set_gain(DEFAULT_GAIN + 0.1);
        pad.set_haptics_on(false);
        pad.set_magnifier_delay(MAGNIFIER_DELAY as f32 + 0.05);
        pad.set_macro_dock_u8(1);
        assert!(pad.take_haptics().is_empty(), "haptics off drops the queue");
        let mut restored = Touchpad::default();
        restored.restore_settings(&pad.settings());
        assert!(near(restored.opacity, 0.45), "opacity persists: {}", restored.opacity);
        assert!(restored.macro_dock == Dock::Left && !restored.haptics_on);
        assert!(near(restored.magnifier_delay as f32, MAGNIFIER_DELAY as f32 + 0.05), "the magnifier delay persists");
        assert!(pad.settings().contains("opacity="), "{}", pad.settings());
        // The short-lived v3.2 stored the magnifier delay as `hold=`; it reads.
        let mut legacy = Touchpad::default();
        legacy.restore_settings("v2;mag=1;hold=0.7;macros=4,5,6,12");
        assert!(near(legacy.magnifier_delay as f32, 0.7), "{}", legacy.magnifier_delay);
        assert_eq!(legacy.recents[0], chords(&[4, 5, 6]), "the v2 board's top row seeds the recent row");
        assert_eq!(legacy.macros[0][0], MacroSlot::Chord(12), "the fourth v2 slot is the first customizable one");
        assert_eq!(legacy.macros[0].len(), MAC_CUSTOM);
    }

    /// Islands never overlap: dragging the button island into the macro board
    /// or the pad stops at their edges; separate by default, Attach locks them
    /// together, Flip swaps sides, Detach frees them.
    #[test]
    fn islands_collide_and_attach_only_explicitly() {
        let mut pad = on();
        let macro_rect = pad.macro_island(SCREEN);
        let btn_rect = pad.btn_island(SCREEN);
        assert!(!macro_rect.intersects(btn_rect), "home places do not overlap");
        // Drag buttons straight at the macro board: they stop short of it.
        let grip = row(&pad, Role::Grip);
        let target = macro_rect.center();
        let mut events = vec![touch(1, TouchPhase::Start, grip), touch(1, TouchPhase::Move, target), touch(1, TouchPhase::End, target)];
        pad.process(&mut events, SCREEN, 1.0);
        assert!(!pad.btn_island(SCREEN).intersects(pad.macro_island(SCREEN).expand(2.0)), "no overlap after the drag");
        assert!(!pad.attached, "proximity never attaches");
        // Attach, then dragging one moves both by the same delta.
        pad.toggle_attach(SCREEN);
        assert!(pad.attached);
        let macro_before = pad.macro_island(SCREEN).min;
        let btn_before = pad.btn_island(SCREEN).min;
        let grip = row(&pad, Role::Grip);
        let dest = grip + Vec2::new(-60.0, -40.0);
        let mut events = vec![touch(2, TouchPhase::Start, grip), touch(2, TouchPhase::Move, dest), touch(2, TouchPhase::End, dest)];
        pad.process(&mut events, SCREEN, 2.0);
        let macro_moved = pad.macro_island(SCREEN).min - macro_before;
        let btn_moved = pad.btn_island(SCREEN).min - btn_before;
        assert!(btn_moved.length() > 10.0, "the pair moved: {btn_moved:?}");
        assert!((macro_moved - btn_moved).length() < 1.0, "together: {macro_moved:?} vs {btn_moved:?}");
        // Flip swaps sides; Detach frees them again.
        let was_right = pad.btn_island(SCREEN).center().x > pad.macro_island(SCREEN).center().x;
        pad.flip_attached(SCREEN);
        let now_right = pad.btn_island(SCREEN).center().x > pad.macro_island(SCREEN).center().x;
        assert_ne!(was_right, now_right, "flip swaps the sides");
        pad.toggle_attach(SCREEN);
        assert!(!pad.attached);
    }

    /// A docked macro board still slides up and down its side, and dragging
    /// well inward undocks it.
    #[test]
    fn docked_macro_slides_vertically() {
        let mut pad = on();
        pad.macro_dock = Dock::Left;
        pad.macro_dock_y = 1.0;
        let grip = macro_row(&pad, Role::MacroGrip);
        let dest = egui::pos2(grip.x, 120.0);
        let mut events = vec![touch(1, TouchPhase::Start, grip), touch(1, TouchPhase::Move, dest), touch(1, TouchPhase::End, dest)];
        pad.process(&mut events, SCREEN, 1.0);
        assert!(pad.macro_dock == Dock::Left, "still docked");
        assert!(pad.macro_island(SCREEN).top() < 200.0, "slid up: {}", pad.macro_island(SCREEN).top());
        assert!(near(pad.macro_island(SCREEN).left(), SCREEN.left() + EDGE));
        let grip = macro_row(&pad, Role::MacroGrip);
        let dest = egui::pos2(grip.x + 300.0, grip.y);
        let mut events = vec![touch(2, TouchPhase::Start, grip), touch(2, TouchPhase::Move, dest), touch(2, TouchPhase::End, dest)];
        pad.process(&mut events, SCREEN, 2.0);
        assert!(pad.macro_dock == Dock::Floating, "dragging inward undocks");
    }

    /// The picker lists the chord catalogue plus every host command, the
    /// filter narrows it, assigning a command slot queues it on tap, and the
    /// Commands footer runs a command outright.
    #[test]
    fn picker_lists_all_commands_and_assigns() {
        let mut pad = on();
        pad.set_commands(vec![
            PickerCommand { id: "model.extrude".into(), label: "Extrude".into(), group: "Model".into() },
            PickerCommand { id: "model.fillet".into(), label: "Fillet".into(), group: "Model".into() },
        ]);
        assert_eq!(pad.picker_entries().len(), usize::from(MACRO_COUNT) + 2);
        pad.picker = Some(Picker { slot: Some(0), filter: "extr".into(), scroll: 0.0 });
        let entries = pad.picker_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].1, "Extrude");
        let row = pad.picker_rows(SCREEN)[0].1.center();
        let mut events = vec![touch(1, TouchPhase::Start, row), touch(1, TouchPhase::End, row)];
        pad.process(&mut events, SCREEN, 1.0);
        assert_eq!(pad.macros[0][0], MacroSlot::Command("model.extrude".into()));
        // Tapping the slot (first customizable cell, below the recent row)
        // queues the command for the host and puts it in the recent row.
        let slot0 = macro_row(&pad, Role::Macro(3));
        let mut events = vec![touch(2, TouchPhase::Start, slot0), touch(2, TouchPhase::End, slot0)];
        pad.process(&mut events, SCREEN, 2.0);
        assert_eq!(pad.take_commands(), ["model.extrude"]);
        assert_eq!(pad.recents[0][0], MacroSlot::Command("model.extrude".into()), "fired commands lead the recent row");
        // The assignment persists.
        let mut restored = Touchpad::default();
        restored.restore_settings(&pad.settings());
        assert_eq!(restored.macros[0][0], MacroSlot::Command("model.extrude".into()));
    }

    /// The recent row is per profile: commands run in one profile never
    /// touch the other's row, duplicates move to the front, and the row
    /// holds three. A v3 board migrates with its top row as the seed.
    #[test]
    fn recent_rows_are_per_profile() {
        let mut pad = on();
        pad.note_recent_command("model.extrude");
        pad.note_recent_command("model.fillet");
        pad.note_recent_command("model.extrude");
        assert_eq!(
            pad.recents[0],
            vec![MacroSlot::Command("model.extrude".into()), MacroSlot::Command("model.fillet".into()), MacroSlot::Chord(0)],
            "front, no duplicate, three kept"
        );
        pad.set_profile(true);
        assert_eq!(pad.recents[1], chords(&[9, 10, 11]), "sketch row untouched by model commands");
        pad.note_recent_command("sketch.line");
        assert_eq!(pad.recents[1][0], MacroSlot::Command("sketch.line".into()));
        pad.set_profile(false);
        assert_eq!(pad.recents[0][0], MacroSlot::Command("model.extrude".into()), "model row kept its own history");
        // Both rows persist, separately.
        let mut restored = Touchpad::default();
        restored.restore_settings(&pad.settings());
        assert_eq!(restored.recents, pad.recents);
        assert!(pad.settings().starts_with("v4;"), "{}", pad.settings());
        // A v3 twelve-slot board: top row seeds recent, nine below stay put.
        let mut legacy = Touchpad::default();
        legacy.restore_settings("v3;macros=c4+c5+c6+c7+c8+c9+c10+c11+c12+c0+c1+c2;macrosk=c9+c10+c11+c5+c6+c2+c0+c1+c7+c8+c3+c12");
        assert_eq!(legacy.recents[0], chords(&[4, 5, 6]));
        assert_eq!(&legacy.macros[0][..3], chords(&[7, 8, 9]).as_slice());
        assert_eq!(legacy.recents[1], chords(&[9, 10, 11]));
        // Preferences edits: assign, clear, reset — per profile.
        pad.set_macro_slot(1, 0, "cmd:sketch.circle");
        assert_eq!(pad.macros[1][0], MacroSlot::Command("sketch.circle".into()));
        pad.set_macro_slot(1, 0, "empty");
        assert_eq!(pad.macros[1][0], MacroSlot::Empty);
        pad.set_macro_slot(1, 0, "nonsense!");
        assert_eq!(pad.macros[1][0], MacroSlot::Empty, "unreadable edits change nothing");
        pad.reset_macros(1);
        assert_eq!(pad.macros[1], default_slots(1));
        assert_eq!(pad.recents[1][0], MacroSlot::Command("sketch.line".into()), "reset keeps the recent row");
    }

    /// The acceleration curve: a creep moves the cursor less than the sensitivity setting, a
    /// fast throw more, and the setting scales both.
    #[test]
    fn the_cursor_accelerates() {
        let pad = on();
        assert!(pad.accel_gain(0.0) < DEFAULT_GAIN);
        assert!(pad.accel_gain(2000.0) > DEFAULT_GAIN);
        assert!(pad.accel_gain(100.0) < pad.accel_gain(1000.0));
        // Timed slides: the same 20 points slowly, then fast, move the cursor further fast.
        let mut pad = on();
        let mut events = down(1, PAD);
        pad.process(&mut events, SCREEN, 1.0);
        let start = pad.cursor.unwrap_or_default();
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(20.0, 0.0))];
        pad.process(&mut events, SCREEN, 1.2);
        let slow = pad.cursor.unwrap_or_default().x - start.x;
        let mid = pad.cursor.unwrap_or_default();
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(40.0, 0.0))];
        pad.process(&mut events, SCREEN, 1.21);
        let fast = pad.cursor.unwrap_or_default().x - mid.x;
        assert!(fast > slow, "slow {slow}, fast {fast}");
    }

    /// The laptop layout: pad in the bottom half between the columns, cursor kept above the
    /// hinge, the top handle moving the split, and the chip switching back.
    #[test]
    fn laptop_layout() {
        let mut pad = on();
        let chip = pad.laptop_chip_rect(SCREEN).center();
        let mut events = vec![touch(1, TouchPhase::Start, chip), touch(1, TouchPhase::End, chip)];
        pad.process(&mut events, SCREEN, 1.0);
        assert!(pad.laptop);
        let hinge = pad.hinge(SCREEN);
        assert!(near(hinge, 300.0));
        let rect = pad.pad(SCREEN);
        assert!(rect.top() > hinge && rect.bottom() <= SCREEN.bottom() - EDGE + 0.01, "{rect:?}");
        assert!(pad.btn_island(SCREEN).right() <= rect.left(), "button column left of the pad");
        assert!(pad.macro_island(SCREEN).left() >= rect.right(), "macro column right of the pad");
        // A hard downward slide stops at the hinge.
        let at = rect.center();
        let mut events = down(2, at);
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = vec![touch(2, TouchPhase::Move, at + Vec2::new(0.0, 5000.0))];
        pad.process(&mut events, SCREEN, 2.1);
        assert!(pad.cursor.unwrap_or_default().y <= hinge, "{:?}", pad.cursor);
        let mut events = up(2, at + Vec2::new(0.0, 5000.0));
        pad.process(&mut events, SCREEN, 2.2);
        // The top handle drags the split, clamped.
        let handle = egui::pos2(rect.center().x, rect.top());
        let mut events = vec![
            touch(3, TouchPhase::Start, handle),
            touch(3, TouchPhase::Move, egui::pos2(handle.x, 60.0)),
            touch(3, TouchPhase::End, egui::pos2(handle.x, 60.0)),
        ];
        pad.process(&mut events, SCREEN, 3.0);
        assert_eq!(pad.split, SPLIT_RANGE.0);
        // The chip switches back to the floating islands.
        let chip = pad.laptop_chip_rect(SCREEN).center();
        let mut events = vec![touch(4, TouchPhase::Start, chip), touch(4, TouchPhase::End, chip)];
        pad.process(&mut events, SCREEN, 4.0);
        assert!(!pad.laptop);
    }

    /// The pie replaces the buttons: a finger held still on the model opens it at the
    /// touch point with the pad off and no island involved, its press never reaching
    /// the app; sliding to MULTI and lifting latches multi-select, and the next canvas
    /// tap clicks with SHIFT. Picking MULTI again unlatches it.
    #[test]
    fn canvas_long_press_opens_the_pie_and_multi_latches() {
        let mut pad = Touchpad::default();
        pad.set_canvas(Some(SCREEN), 120.0, POINTS_PER_CM);
        pad.process(&mut Vec::new(), SCREEN, 0.0);
        assert!(!pad.enabled);
        let at = egui::pos2(400.0, 300.0);
        let mut events = down(1, at);
        assert!(!pad.process(&mut events, SCREEN, 1.0), "a candidate does not spoil multi-finger taps");
        assert!(events.is_empty(), "the press is held back while the gesture decides: {events:?}");
        let delay = pad.hold_repaint_delay(1.0).expect("a wake is due for the canvas pie");
        assert!(near(delay, PIE_HOLD as f32), "{delay}");
        let mut events = Vec::new();
        assert!(pad.process(&mut events, SCREEN, 1.0 + PIE_HOLD + 0.01));
        assert_eq!(pad.pie.as_ref().map(|pie| pie.centre), Some(at), "the pie opens at the touch point");
        assert_eq!(events, vec![Event::PointerMoved(at)], "no click under the pie: {events:?}");
        assert_eq!(pad.batch_fingers(), [1]);
        // Slide up to MULTI (the top slice) and lift: multi-select latches.
        let mut events = vec![touch(1, TouchPhase::Move, at + Vec2::new(0.0, -60.0))];
        pad.process(&mut events, SCREEN, 1.6);
        assert_eq!(pad.pie.as_ref().and_then(|pie| pie.selected), Some(0));
        let mut events = up(1, at + Vec2::new(0.0, -60.0));
        pad.process(&mut events, SCREEN, 1.7);
        assert!(pad.multi && pad.pie.is_none());
        assert_eq!(pad.batch_cancels(), [1], "the raw-stream lift becomes a cancel");
        let shift = Modifiers { shift: true, ..Modifiers::NONE };
        assert_eq!(pad.modifiers(), shift, "MULTI's SHIFT rides pad-off too");
        assert!(events.contains(&Event::ModifiersChanged(shift)), "{events:?}");
        // A canvas tap now clicks with SHIFT in its own events: additive selection.
        let mut events = down(2, at);
        pad.process(&mut events, SCREEN, 2.0);
        assert_eq!(events, vec![Event::ModifiersChanged(shift)], "only MULTI's SHIFT goes out; the press waits: {events:?}");
        let mut events = up(2, at);
        pad.process(&mut events, SCREEN, 2.1);
        assert!(
            events.iter().any(|e| matches!(e, Event::PointerButton { pressed: true, modifiers, .. } if *modifiers == shift)),
            "the tap's press carries SHIFT: {events:?}"
        );
        // MULTI again unlatches, and the clearing event goes out.
        let mut events = down(3, at);
        pad.process(&mut events, SCREEN, 3.0);
        pad.process(&mut Vec::new(), SCREEN, 3.0 + PIE_HOLD + 0.01);
        let mut events = vec![touch(3, TouchPhase::Move, at + Vec2::new(0.0, -60.0)), touch(3, TouchPhase::End, at + Vec2::new(0.0, -60.0))];
        pad.process(&mut events, SCREEN, 3.6);
        assert!(!pad.multi);
        assert_eq!(pad.modifiers(), Modifiers::NONE);
        assert!(events.contains(&Event::ModifiersChanged(Modifiers::NONE)), "{events:?}");
        // Above the toolbar's bottom edge there is no canvas pie: the touch is the app's.
        let mut events = down(4, egui::pos2(400.0, 60.0));
        pad.process(&mut events, SCREEN, 4.0);
        assert_eq!(events, down(4, egui::pos2(400.0, 60.0)), "a toolbar touch passes through untouched");
        pad.process(&mut Vec::new(), SCREEN, 4.0 + PIE_HOLD + 0.01);
        assert!(pad.pie.is_none());
    }

    /// A canvas tap, a canvas drag and a second finger all hand the held-back press to
    /// the app untouched: tap select, orbit/box and two-finger gestures keep working.
    #[test]
    fn canvas_tap_drag_and_second_finger_pass_through() {
        let mut pad = Touchpad::default();
        pad.set_canvas(Some(SCREEN), 120.0, POINTS_PER_CM);
        pad.process(&mut Vec::new(), SCREEN, 0.0);
        let at = egui::pos2(400.0, 300.0);
        // Tap: press and release replay in order on the lift.
        let mut events = down(1, at);
        pad.process(&mut events, SCREEN, 1.0);
        assert!(events.is_empty());
        let mut events = up(1, at);
        assert!(!pad.process(&mut events, SCREEN, 1.1));
        assert_eq!(events.len(), 6, "touch, move, press, end, release, gone: {events:?}");
        assert!(pad.pie.is_none() && pad.canvas_down == 0);
        // Drag past the hold slop (28 points): the press and moves
        // replay, the rest passes through, and no pie opens however long it then holds.
        let mut events = down(2, at);
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = vec![touch(2, TouchPhase::Move, at + Vec2::new(120.0, 0.0)), Event::PointerMoved(at + Vec2::new(120.0, 0.0))];
        pad.process(&mut events, SCREEN, 2.1);
        assert_eq!(events.len(), 5, "the held-back press replays with the drag: {events:?}");
        assert!(pad.pie.is_none());
        let mut events = vec![touch(2, TouchPhase::Move, at + Vec2::new(160.0, 0.0))];
        pad.process(&mut events, SCREEN, 2.2);
        assert_eq!(events.len(), 1, "later moves pass straight through");
        let mut events = up(2, at + Vec2::new(160.0, 0.0));
        pad.process(&mut events, SCREEN, 2.3);
        assert_eq!(events.len(), 3);
        assert_eq!(pad.canvas_down, 0);
        // A second finger: the first press replays before it, neither becomes the pie,
        // and holding both still opens nothing.
        let mut events = down(3, at);
        pad.process(&mut events, SCREEN, 3.0);
        assert!(events.is_empty());
        let mut events = vec![touch(4, TouchPhase::Start, at + Vec2::new(60.0, 0.0))];
        assert!(!pad.process(&mut events, SCREEN, 3.05), "two fingers are the app's, taps unspoiled");
        assert_eq!(events.len(), 4, "first press replayed, then the second finger: {events:?}");
        pad.process(&mut Vec::new(), SCREEN, 3.05 + PIE_HOLD + 0.1);
        assert!(pad.pie.is_none(), "two still fingers are not the pie");
        let mut events = vec![touch(3, TouchPhase::End, at), touch(4, TouchPhase::End, at + Vec2::new(60.0, 0.0))];
        pad.process(&mut events, SCREEN, 3.7);
        assert_eq!(pad.canvas_down, 0);
    }

    /// The canvas pie is a normal long press: 0.45 s within the islands' 28-point
    /// drift allowance, with no 1 cm / 0.5 s rule — that rule is the magnifier's.
    /// A settle inside the slop opens the pie where the finger settled; a slide
    /// past it is a drag that cancels the pie, however long it then holds. A pad
    /// slide never opens the pie either.
    #[test]
    fn canvas_pie_is_a_normal_long_press() {
        let mut pad = Touchpad::default();
        pad.set_canvas(Some(SCREEN), 120.0, 40.0);
        pad.process(&mut Vec::new(), SCREEN, 0.0);
        let at = egui::pos2(400.0, 300.0);
        let mut events = down(1, at);
        pad.process(&mut events, SCREEN, 1.0);
        let mut events = vec![touch(1, TouchPhase::Move, at + Vec2::new(20.0, 0.0))];
        pad.process(&mut events, SCREEN, 1.1);
        assert!(events.is_empty(), "within the hold slop the press still waits: {events:?}");
        pad.process(&mut Vec::new(), SCREEN, 1.0 + PIE_HOLD - 0.01);
        assert!(pad.pie.is_none(), "not before the long press is due");
        pad.process(&mut Vec::new(), SCREEN, 1.0 + PIE_HOLD + 0.01);
        assert_eq!(pad.pie.as_ref().map(|pie| pie.centre), Some(at + Vec2::new(20.0, 0.0)), "the pie opens where the finger settled");
        assert!(!pad.magnifier_shown, "a canvas touch never raises the magnifier");
        let mut events = up(1, at + Vec2::new(20.0, 0.0));
        pad.process(&mut events, SCREEN, 1.6);
        assert!(pad.pie.is_none());
        // Past the slop: replayed as a drag, and holding afterwards opens nothing.
        let mut events = down(2, at);
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = vec![touch(2, TouchPhase::Move, at + Vec2::new(40.0, 0.0))];
        pad.process(&mut events, SCREEN, 2.1);
        assert!(!events.is_empty(), "past the hold slop the press replays: {events:?}");
        pad.process(&mut Vec::new(), SCREEN, 2.0 + PIE_HOLD + 0.5);
        assert!(pad.pie.is_none());
        let mut events = up(2, at + Vec2::new(40.0, 0.0));
        pad.process(&mut events, SCREEN, 3.0);
        // A still pad finger is the magnifier's, never the pie's.
        let mut pad = on();
        pad.set_canvas(Some(SCREEN), 120.0, POINTS_PER_CM);
        let mut events = down(1, PAD);
        pad.process(&mut events, SCREEN, 1.0);
        pad.process(&mut Vec::new(), SCREEN, 1.0 + PIE_HOLD + 0.5);
        assert!(pad.pie.is_none(), "the pie opens on display touch only, not on the pad");
    }

    /// The 1 cm / 0.5 s rule is the magnifier's, on pad touch only: the bubble
    /// appears once the pad finger has stayed within 1 cm for the delay, a quick
    /// slide out of the circle restarts it (no flash), a cursor move over 10 mm
    /// takes it down again, and a direct canvas touch never raises it. The
    /// circle is 1 cm of glass at the host's density; a bogus density falls back.
    #[test]
    fn magnifier_waits_for_the_pad_finger_to_settle() {
        let mut pad = on();
        pad.set_canvas(Some(SCREEN), 120.0, 40.0);
        assert!(near(pad.magnifier_slop, 40.0), "{}", pad.magnifier_slop);
        // Still on the pad: nothing before the delay, the bubble after it.
        let mut events = down(1, PAD);
        pad.process(&mut events, SCREEN, 1.0);
        assert!(!pad.magnifier_shown);
        let delay = pad.hold_repaint_delay(1.0).expect("a wake is due for the magnifier");
        assert!(near(delay, MAGNIFIER_DELAY as f32), "{delay}");
        pad.process(&mut Vec::new(), SCREEN, 1.0 + MAGNIFIER_DELAY - 0.01);
        assert!(!pad.magnifier_shown, "not before the delay is up");
        pad.process(&mut Vec::new(), SCREEN, 1.0 + MAGNIFIER_DELAY + 0.01);
        assert!(pad.magnifier_shown, "settled within 1 cm for the delay: the bubble is up");
        // Once up, a slide that moves the cursor over 10 mm takes it down again,
        // and the lift keeps it down.
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(150.0, 0.0))];
        pad.process(&mut events, SCREEN, 1.7);
        assert!(!pad.magnifier_shown, "moving the cursor over 10 mm hides the bubble");
        let mut events = up(1, PAD + Vec2::new(150.0, 0.0));
        pad.process(&mut events, SCREEN, 1.8);
        assert!(!pad.magnifier_shown, "the lift takes the bubble down");
        // A quick slide out of the 1 cm circle restarts it: no bubble at the
        // original delay, the bubble one delay after the finger settled again.
        let mut events = down(2, PAD);
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = vec![touch(2, TouchPhase::Move, PAD + Vec2::new(50.0, 0.0))];
        pad.process(&mut events, SCREEN, 2.1);
        pad.process(&mut Vec::new(), SCREEN, 2.0 + MAGNIFIER_DELAY + 0.01);
        assert!(!pad.magnifier_shown, "leaving the circle within the delay: no bubble");
        pad.process(&mut Vec::new(), SCREEN, 2.1 + MAGNIFIER_DELAY + 0.01);
        assert!(pad.magnifier_shown, "settled in the restarted circle: the bubble is up");
        let mut events = up(2, PAD + Vec2::new(50.0, 0.0));
        pad.process(&mut events, SCREEN, 2.8);
        // A direct touch on the model (pad on, outside the islands) is the pie's
        // gesture, never the magnifier's, however long it holds.
        let at = egui::pos2(400.0, 200.0);
        let mut events = down(3, at);
        pad.process(&mut events, SCREEN, 3.0);
        pad.process(&mut Vec::new(), SCREEN, 3.0 + MAGNIFIER_DELAY + 0.1);
        assert!(pad.pie.is_some(), "the canvas long press opens the pie");
        assert!(!pad.magnifier_shown, "canvas touch never raises the magnifier");
        let mut events = up(3, at);
        pad.process(&mut events, SCREEN, 3.8);
        // Switched off in the settings, it never appears.
        pad.magnifier_on = false;
        let mut events = down(4, PAD);
        pad.process(&mut events, SCREEN, 4.0);
        pad.process(&mut Vec::new(), SCREEN, 4.0 + MAGNIFIER_DELAY + 0.1);
        assert!(!pad.magnifier_shown);
        pad.set_canvas(Some(SCREEN), 120.0, f32::NAN);
        assert!(near(pad.magnifier_slop, MAGNIFIER_CM * POINTS_PER_CM), "{}", pad.magnifier_slop);
    }

    /// István's 10 mm rule: once the bubble is up, small cursor moves keep it,
    /// a move over 10 mm from where the cursor settled hides it, it stays down
    /// while the finger keeps moving, and it returns only after the finger
    /// settles within a fresh 1 cm circle for the magnifier delay.
    #[test]
    fn magnifier_hides_when_the_cursor_moves_over_10mm() {
        let mut pad = on();
        // 40 points per centimetre, so the 10 mm circle is 40 points.
        pad.set_canvas(Some(SCREEN), 120.0, 40.0);
        let mut events = down(1, PAD);
        pad.process(&mut events, SCREEN, 1.0);
        pad.process(&mut Vec::new(), SCREEN, 1.0 + MAGNIFIER_DELAY + 0.01);
        assert!(pad.magnifier_shown, "settled: the bubble is up");
        // A small slide moves the cursor well under 10 mm: the bubble stays.
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(20.0, 0.0))];
        pad.process(&mut events, SCREEN, 1.8);
        assert!(pad.magnifier_shown, "a cursor move within 10 mm keeps the bubble");
        // Sliding on past 10 mm from the settled spot hides it.
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(70.0, 0.0))];
        pad.process(&mut events, SCREEN, 1.9);
        assert!(!pad.magnifier_shown, "over 10 mm from settled: the bubble is down");
        // It stays down while the finger keeps moving, however long that takes:
        // each leg out of the fresh circle restarts the settle delay.
        for (at, when) in [(120.0, 2.0), (170.0, 2.4), (220.0, 2.9)] {
            let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(at, 0.0))];
            pad.process(&mut events, SCREEN, when);
            assert!(!pad.magnifier_shown, "still moving at {when}: no bubble");
        }
        // Settled again: nothing before the delay, the bubble after it.
        pad.process(&mut Vec::new(), SCREEN, 2.9 + MAGNIFIER_DELAY - 0.01);
        assert!(!pad.magnifier_shown, "re-settling: not before the delay is up");
        pad.process(&mut Vec::new(), SCREEN, 2.9 + MAGNIFIER_DELAY + 0.01);
        assert!(pad.magnifier_shown, "settled anew for the delay: the bubble is back");
        // Exactly 10 mm from the new settled spot still keeps it; past that hides it.
        let settled = pad.magnifier_cursor.expect("the settled cursor is remembered");
        pad.cursor = Some(settled + Vec2::new(pad.magnifier_slop, 0.0));
        pad.process(&mut Vec::new(), SCREEN, 3.6);
        assert!(pad.magnifier_shown, "exactly 10 mm keeps the bubble");
        pad.cursor = Some(settled + Vec2::new(pad.magnifier_slop + 1.0, 0.0));
        pad.process(&mut Vec::new(), SCREEN, 3.7);
        assert!(!pad.magnifier_shown, "past 10 mm hides the bubble");
        let mut events = up(1, PAD + Vec2::new(220.0, 0.0));
        pad.process(&mut events, SCREEN, 3.8);
        assert!(!pad.magnifier_shown, "the lift keeps the bubble down");
    }

    /// The magnifier bubble never covers the toolbar: near the top it flips below the
    /// cursor, and its top edge stays at or below the toolbar's bottom.
    #[test]
    fn magnifier_stays_below_the_toolbar() {
        let toolbar = 150.0;
        // Cursor just below the toolbar: above would cross it, so the bubble flips under.
        let centre = magnifier_centre(egui::pos2(400.0, 200.0), SCREEN, toolbar);
        assert!(centre.y - 80.0 >= toolbar, "bubble top {} over the toolbar", centre.y - 80.0);
        assert!(centre.y > 200.0, "flipped below the cursor: {centre:?}");
        // Cursor mid-screen: the bubble sits above it as before.
        let centre = magnifier_centre(egui::pos2(400.0, 500.0), SCREEN, toolbar);
        assert!(near(centre.y, 370.0), "{centre:?}");
        // Cursor at the very top edge of the canvas: still below the toolbar.
        let centre = magnifier_centre(egui::pos2(400.0, 150.0), SCREEN, toolbar);
        assert!(centre.y - 80.0 >= toolbar, "{centre:?}");
        // And inside the screen at the sides and bottom.
        let centre = magnifier_centre(egui::pos2(790.0, 590.0), SCREEN, toolbar);
        assert!(centre.x + 80.0 <= SCREEN.right() && centre.y + 80.0 <= SCREEN.bottom(), "{centre:?}");
    }
}
