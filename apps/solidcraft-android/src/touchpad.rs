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
//! - hold BAL and slide on the pad: the same drag, with a real button held; a JOBB tap
//!   right-clicks at the cursor (menu, Delete, end a tool), sliding JOBB right-drags, and
//!   holding JOBB still opens a pie menu at the cursor: slide towards a slice (ISMÉT, DEL,
//!   MÉRET, TRIM, UNDO, ESC) and lift to run it, lift in the centre for KERES (the app's
//!   command search), slide back to the centre and lift to cancel;
//! - CTRL/SHIFT latch: clicks and drags carry the modifier (add/toggle selection) until tapped
//!   off or the pad is switched off;
//! - two-finger tap on the pad: a right-click at the cursor; two-finger slide: scroll (wheel)
//!   at the cursor, so the view zooms;
//! - the pad island resizes by its top and left handles; the button island moves by its GOMBOK
//!   grip and docks to the screen edges (double-tap the grip to put it back beside the pad);
//! - a third island, MAKRÓ, holds four macro buttons (UNDO, REDO, ESC, DEL to start): a tap
//!   sends the macro's key chord, a long press cycles the slot through the catalogue, the ×
//!   hides the island and the MAKRÓ chip above the pad brings it back; it moves and docks by
//!   its grip like the button island;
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
/// The button island: its width, and the rows' heights (grip, BAL, JOBB, separator, CTRL,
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
/// The macro island: its width and its rows' heights (grip, then four macro buttons).
const MAC_W: f32 = 88.0;
const MAC_H: f32 = 44.0;
/// Holding JOBB this long, in seconds, opens the pie; holding a macro this long cycles it.
const PIE_HOLD: f64 = 0.45;
const MACRO_HOLD: f64 = 0.55;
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

/// One macro the MAKRÓ island can hold: its label and the key chord a tap sends, which is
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
        4 => ("ISMÉT", egui::Key::R, shift),
        5 => ("MÉRET", egui::Key::D, Modifiers::NONE),
        6 => ("TRIM", egui::Key::T, Modifiers::NONE),
        7 => ("KERES", egui::Key::S, Modifiers::NONE),
        8 => ("ENTER", egui::Key::Enter, Modifiers::NONE),
        9 => ("VONAL", egui::Key::L, Modifiers::NONE),
        10 => ("KÖR", egui::Key::C, Modifiers::NONE),
        11 => ("TÉGLALAP", egui::Key::R, Modifiers::NONE),
        12 => ("MENTÉS", egui::Key::S, ctrl),
        _ => ("UNDO", egui::Key::Z, ctrl),
    }
}

/// How many macros the catalogue holds; a slot cycles through all of them.
const MACRO_COUNT: u8 = 13;

/// The pie's slices, clockwise from the top: label and macro-catalogue index, so a slice
/// sends the same chord as the macro of that name. The centre is KERES (index 7).
const PIE_SLICES: [(&str, u8); 6] = [("ISMÉT", 4), ("DEL", 3), ("MÉRET", 5), ("TRIM", 6), ("UNDO", 0), ("ESC", 2)];

/// The pie while it is open at the cursor.
struct Pie {
    centre: Pos2,
    /// The slice the JOBB finger points at, if it has left the centre.
    selected: Option<usize>,
    /// The finger has left the centre once: lifting back in the centre cancels instead of
    /// running KERES.
    left_centre: bool,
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
    MacroChip,
    LaptopChip,
    ResizeHeight,
    ResizeWidth,
    Toggle,
    SensChip,
    SensSlider,
    HintClose,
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
    /// When it landed, on the caller's clock: the JOBB and macro long presses time from it.
    since: f64,
    /// A macro finger that already cycled its slot this hold, so it does not fire on lift.
    cycled: bool,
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
    /// A primary press is held at the cursor (double-tap-drag or BAL held).
    dragging: bool,
    /// BAL is the finger holding that press.
    bal_held: bool,
    /// JOBB is down but its press is not out yet: a tap right-clicks on lift, a slide
    /// right-drags, a still hold opens the pie, so the press waits for the gesture to say
    /// which it is.
    jobb_pending: bool,
    /// JOBB holds a secondary press at the cursor (it slid into a right-drag).
    jobb_held: bool,
    /// The pie, while JOBB's long press holds it open at the cursor.
    pie: Option<Pie>,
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
    macros: [u8; 4],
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
            drag_armed: false,
            scrolling: false,
            last_tap: None,
            last_grip_tap: None,
            last_macro_grip_tap: None,
            macro_shown: true,
            macro_frac: None,
            macros: [0, 1, 2, 3],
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
    /// The settings as one short string for eframe storage, versioned so a later format can
    /// tell itself apart: `v2;ph=0.420000;pw=0.720000;gain=1.600000;sens=0;hint=0;btn=-;
    /// mac=1;macfrac=-;macros=0,1,2,3;lap=0;split=0.500000`, where `btn` and `macfrac` are
    /// the islands' travel shares (`x,y`, each 0..=1) or `-` for their home places, and
    /// `macros` the four slots' catalogue indices. Whether the pad is on, the latched
    /// modifiers and the cursor are left out on purpose.
    pub fn settings(&self) -> String {
        let share = |frac: Option<Vec2>| match frac {
            Some(frac) => format!("{:.6},{:.6}", clamped_or(frac.x, (0.0, 1.0), 0.0), clamped_or(frac.y, (0.0, 1.0), 0.0)),
            None => "-".to_string(),
        };
        format!(
            "v2;ph={:.6};pw={:.6};gain={:.6};sens={};hint={};btn={};mac={};macfrac={};macros={},{},{},{};lap={};split={:.6}",
            clamped_or(self.pad_height, PAD_HEIGHT_RANGE, PAD_HEIGHT),
            clamped_or(self.pad_width, PAD_WIDTH_RANGE, PAD_WIDTH),
            clamped_or(self.gain, GAIN_RANGE, DEFAULT_GAIN),
            u8::from(self.sens_open),
            u8::from(self.hint_dismissed),
            share(self.btn_frac),
            u8::from(self.macro_shown),
            share(self.macro_frac),
            self.macros[0] % MACRO_COUNT,
            self.macros[1] % MACRO_COUNT,
            self.macros[2] % MACRO_COUNT,
            self.macros[3] % MACRO_COUNT,
            u8::from(self.laptop),
            clamped_or(self.split, SPLIT_RANGE, SPLIT),
        )
    }

    /// Read back what [`Touchpad::settings`] wrote (the v1 string an older build stored
    /// reads too; the fields it has no words for keep their defaults). The stored string is
    /// hostile until proven otherwise — an old version, a truncated write, a hand edit — so
    /// every field falls back to its default on its own when it is missing or unreadable,
    /// every number is clamped to its range, and nothing here can panic. An unknown version
    /// is not guessed at: all defaults. Only the settings change; the pad stays off,
    /// unlatched, cursor unplaced.
    pub fn restore_settings(&mut self, stored: &str) {
        let (mut pad_height, mut pad_width, mut gain) = (PAD_HEIGHT, PAD_WIDTH, DEFAULT_GAIN);
        let (mut sens_open, mut hint_dismissed, mut btn_frac) = (false, false, None);
        let (mut macro_shown, mut macro_frac, mut macros) = (true, None, [0, 1, 2, 3]);
        let (mut laptop, mut split) = (false, SPLIT);
        // A real settings string is well under two hundred bytes; anything far longer is not one.
        if stored.len() <= 512 {
            let mut fields = stored.split(';');
            if fields.next().is_some_and(|version| matches!(version.trim(), "v1" | "v2")) {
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
                        "macros" => macros = parsed_macros(value).unwrap_or(macros),
                        "lap" => laptop = parsed_flag(value).unwrap_or(laptop),
                        "split" => split = parsed(value, SPLIT_RANGE).unwrap_or(split),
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
        self.laptop = laptop;
        self.split = split;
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

    /// The macro island's size.
    fn macro_size() -> Vec2 {
        Vec2::new(MAC_W, BTN_PAD * 2.0 + GRIP_H + MAC_H * 4.0 + BTN_GAP * 4.0)
    }

    /// The macro island's rect: where it was left, or above the button island's home; in the
    /// laptop layout the bottom half's right column. Clamped on-screen like the button island.
    fn macro_island(&self, screen: Rect) -> Rect {
        let size = Self::macro_size();
        if self.laptop {
            return Rect::from_min_size(egui::pos2(screen.right() - EDGE - size.x, screen.bottom() - EDGE - size.y), size);
        }
        // Home is above the button island's home, not wherever it was left, so moving one
        // island never drags the other's home (or covers its grip).
        let pad = self.pad(screen);
        let btn_home = egui::pos2((pad.left() - GAP - BTN_W).max(screen.left() + EDGE), screen.bottom() - EDGE - Self::btn_size().y);
        let home = egui::pos2(btn_home.x, btn_home.y - GAP - size.y);
        let at = self.macro_frac.map_or(home, |frac| island_at(frac, screen, size));
        Rect::from_min_size(at.clamp(screen.min, (screen.max - size).max(screen.min)), size)
    }

    /// The macro island's rows: grip, then the four slots.
    fn macro_rows(island: Rect) -> [(Role, Rect); 5] {
        let x = island.left() + BTN_PAD;
        let w = island.width() - BTN_PAD * 2.0;
        let rows = [(Role::MacroGrip, GRIP_H), (Role::Macro(0), MAC_H), (Role::Macro(1), MAC_H), (Role::Macro(2), MAC_H), (Role::Macro(3), MAC_H)];
        let mut y = island.top() + BTN_PAD;
        rows.map(|(role, h)| {
            let rect = Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, h));
            y += h + BTN_GAP;
            (role, rect)
        })
    }

    /// The macro island's × zone: its grip row's right end.
    fn macro_close(island: Rect) -> Rect {
        Rect::from_min_size(egui::pos2(island.right() - 34.0, island.top()), Vec2::new(34.0, BTN_PAD + GRIP_H))
    }

    /// The button island's rows: grip, BAL, JOBB, CTRL, SHIFT.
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

    /// The MAKRÓ chip's rect, right of the sensitivity chip; it shows only while the macro
    /// island is hidden, and brings it back.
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
        if !self.macro_shown && self.macro_chip_rect(screen).contains(pos) {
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
                if Self::macro_close(island).contains(pos) {
                    return Some(Role::MacroClose);
                }
                for (role, rect) in Self::macro_rows(island) {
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
        if !self.enabled {
            return Modifiers::NONE;
        }
        Modifiers { ctrl: self.ctrl, command: self.ctrl, shift: self.shift, ..Modifiers::NONE }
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
            self.dragging = false;
            self.bal_held = false;
            self.jobb_pending = false;
            self.jobb_held = false;
            self.pie = None;
            self.ctrl = false;
            self.shift = false;
            self.fingers.clear();
            self.drag_armed = false;
            self.scrolling = false;
            self.pending.push(Event::PointerGone);
        }
    }

    /// The island fingers in the last batch [`Touchpad::process`] saw, by touch id.
    pub fn batch_fingers(&self) -> &[u64] {
        &self.batch
    }

    /// The vibrations queued since the last call, oldest first, for the host to play.
    pub fn take_haptics(&mut self) -> Vec<Haptic> {
        std::mem::take(&mut self.haptics)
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

    /// Rewrite one frame's input: the islands' fingers come out, mouse events at the cursor go
    /// in. `now` is seconds on any steady clock. True while an island holds a finger, so the
    /// caller spoils the multi-finger taps and keeps frames coming.
    pub fn process(&mut self, events: &mut Vec<Event>, screen: Rect, now: f64) -> bool {
        self.screen = Some(screen);
        let cursor = *self.cursor.get_or_insert_with(|| egui::pos2(screen.center().x, screen.top() + screen.height() * 0.35));
        self.cursor = Some(self.clamp_cursor(cursor, screen));
        self.batch.clear();
        let mut out: Vec<Event> = std::mem::take(&mut self.pending);
        for event in std::mem::take(events) {
            match event {
                Event::Touch { .. } => self.touch(event, screen, now, &mut out),
                Event::PointerMoved(_) | Event::PointerGone => {
                    let gone = matches!(event, Event::PointerGone);
                    if !self.pointer_is_ours() {
                        out.push(event);
                    }
                    if gone {
                        self.suppress_pointer = false;
                    }
                }
                Event::PointerButton { button: PointerButton::Primary, .. } if self.pointer_is_ours() => {}
                _ => out.push(event),
            }
        }
        self.long_presses(now, &mut out);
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
        !self.fingers.is_empty()
    }

    /// The cursor kept on the screen, and in the laptop layout above the hinge, where the
    /// model is.
    fn clamp_cursor(&self, cursor: Pos2, screen: Rect) -> Pos2 {
        let max = if self.laptop { egui::pos2(screen.right(), (self.hinge(screen) - 2.0).max(screen.top())) } else { screen.max };
        cursor.clamp(screen.min, max.max(screen.min))
    }

    /// The long presses, checked every frame while a finger is held: JOBB held still opens
    /// the pie at the cursor, a macro held still cycles its slot. Neither fires twice in
    /// one hold.
    fn long_presses(&mut self, now: f64, out: &mut Vec<Event>) {
        if self.jobb_pending && self.pie.is_none() {
            let held = self.fingers.iter().find(|f| f.role == Role::Jobb).is_some_and(|f| now - f.since >= PIE_HOLD && f.strayed <= TAP_SLOP);
            if held {
                self.jobb_pending = false;
                if let Some(cursor) = self.cursor {
                    self.pie = Some(Pie { centre: cursor, selected: None, left_centre: false });
                    self.haptics.push(Haptic::Pie);
                    out.push(Event::PointerMoved(cursor));
                }
            }
        }
        let mut cycle = None;
        for finger in &mut self.fingers {
            if let Role::Macro(slot) = finger.role
                && !finger.cycled
                && now - finger.since >= MACRO_HOLD
                && finger.strayed <= TAP_SLOP
            {
                finger.cycled = true;
                cycle = Some(slot);
            }
        }
        if let Some(slot) = cycle
            && let Some(entry) = self.macros.get_mut(usize::from(slot))
        {
            *entry = (*entry + 1) % MACRO_COUNT;
            self.haptics.push(Haptic::Latch);
        }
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
        let ours = self.fingers.iter().any(|f| f.id == id);
        match phase {
            TouchPhase::Start => {
                if self.pointer_touch.is_none() {
                    self.pointer_touch = Some(id);
                }
                match self.role_at(screen, pos) {
                    Some(role) if self.pad_fingers() < 3 || role != Role::Pad => {
                        self.land(id, role, pos, screen, now, out);
                        self.batch.push(id.0);
                    }
                    _ => out.push(event),
                }
            }
            TouchPhase::Move if ours => {
                self.batch.push(id.0);
                self.slide(id, pos, screen, now, out);
            }
            TouchPhase::End | TouchPhase::Cancel if ours => {
                self.batch.push(id.0);
                if self.pointer_touch == Some(id) {
                    self.pointer_touch = None;
                    self.suppress_pointer = true;
                }
                self.lift(id, pos, phase == TouchPhase::Cancel, screen, now, out);
            }
            _ => {
                if matches!(phase, TouchPhase::End | TouchPhase::Cancel) && self.pointer_touch == Some(id) {
                    self.pointer_touch = None;
                }
                out.push(event);
            }
        }
    }

    /// A finger landed on an island part.
    fn land(&mut self, id: TouchId, role: Role, pos: Pos2, screen: Rect, now: f64, out: &mut Vec<Event>) {
        let grab = if role == Role::MacroGrip { pos - self.macro_island(screen).min } else { pos - self.btn_island(screen).min };
        match role {
            Role::Pad => {
                if self.pad_fingers() == 0 {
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
            Role::Jobb => {
                if let Some(pie) = &mut self.pie {
                    // Steer by the finger's direction from where JOBB landed.
                    let landed = self.fingers.iter().find(|f| f.id == id).map_or(pos, |f| f.landed);
                    let offset = pos - landed;
                    if offset.length() < PIE_CENTRE {
                        pie.selected = None;
                    } else {
                        pie.left_centre = true;
                        let angle = offset.y.atan2(offset.x) + std::f32::consts::FRAC_PI_2;
                        let step = std::f32::consts::TAU / PIE_SLICES.len() as f32;
                        let index = ((angle + step / 2.0).rem_euclid(std::f32::consts::TAU) / step) as usize;
                        pie.selected = Some(index.min(PIE_SLICES.len() - 1));
                    }
                } else if self.jobb_pending && strayed > TAP_SLOP {
                    // Slid before the hold: a right-drag, press out now.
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
                let min = screen.min + Vec2::splat(4.0);
                let max = screen.max - size - Vec2::splat(4.0);
                self.btn_frac = Some(island_frac_of((pos - grab).clamp(min, max.max(min)), screen, size));
            }
            Role::MacroGrip if !self.laptop => {
                let size = Self::macro_size();
                let min = screen.min + Vec2::splat(4.0);
                let max = screen.max - size - Vec2::splat(4.0);
                self.macro_frac = Some(island_frac_of((pos - grab).clamp(min, max.max(min)), screen, size));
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
            Role::Jobb => {
                if let Some(pie) = self.pie.take() {
                    // A slice runs its macro; the centre runs KERES, unless the finger went
                    // out and came back, which cancels.
                    let fire = match pie.selected {
                        Some(index) => PIE_SLICES.get(index).map(|(_, macro_index)| *macro_index),
                        None if !pie.left_centre && !cancelled => Some(7),
                        None => None,
                    };
                    if let Some(macro_index) = fire {
                        self.send_macro(macro_index, out);
                        self.haptics.push(Haptic::Pie);
                    }
                } else if self.jobb_held {
                    self.jobb_held = false;
                    if let Some(cursor) = self.cursor {
                        out.push(button(cursor, PointerButton::Secondary, false, self.modifiers()));
                    }
                } else if self.jobb_pending {
                    self.jobb_pending = false;
                    if tap {
                        self.click(PointerButton::Secondary, out);
                    }
                }
            }
            Role::Macro(slot) => {
                if tap && !finger.cycled {
                    let index = self.macros.get(usize::from(slot)).copied().unwrap_or(0);
                    self.send_macro(index, out);
                }
            }
            Role::MacroGrip => {
                if tap {
                    if self.last_macro_grip_tap.is_some_and(|t| now - t <= DOUBLE_TAP_TIME) {
                        self.macro_frac = None;
                        self.last_macro_grip_tap = None;
                    } else {
                        self.last_macro_grip_tap = Some(now);
                    }
                } else if !self.laptop && self.macro_frac.is_some() {
                    let at = self.macro_island(screen).min;
                    let target = docked(at, screen, Self::macro_size());
                    if target != at {
                        self.haptics.push(Haptic::Snap);
                    }
                    self.macro_frac = Some(island_frac_of(target, screen, Self::macro_size()));
                }
            }
            Role::MacroClose if tap => self.macro_shown = false,
            Role::MacroChip if tap => self.macro_shown = true,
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
                } else if !self.laptop && self.btn_frac.is_some() {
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

    /// Draw the toggle, and while on, the islands and the cursor, over the app. Taps are
    /// handled in [`Touchpad::process`]; this only paints.
    pub fn draw(&mut self, ctx: &egui::Context) {
        let screen = ctx.content_rect();
        self.screen = Some(screen);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("sc_touchpad")));
        if self.enabled {
            self.draw_islands(&painter, ctx, screen);
            self.draw_pie(&painter, ctx);
        }
        self.draw_toggle(&painter, screen);
    }

    fn draw_islands(&self, painter: &egui::Painter, ctx: &egui::Context, screen: Rect) {
        let fill = Color32::from_rgba_unmultiplied(16, 20, 28, 150);
        let edge = Stroke::new(1.0, Color32::from_white_alpha(90));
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
            let target = docked(island.min, screen, Self::macro_size());
            if target != island.min {
                painter.rect_stroke(
                    Rect::from_min_size(target, Self::macro_size()),
                    14.0,
                    Stroke::new(2.0, Color32::from_rgb(80, 220, 120)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        // The hinge line in the laptop layout, so the fold reads as the boundary it is.
        if self.laptop {
            let y = self.hinge(screen);
            painter.line_segment(
                [egui::pos2(screen.left() + EDGE, y), egui::pos2(screen.right() - EDGE, y)],
                Stroke::new(2.0, Color32::from_white_alpha(110)),
            );
        }
        // The pad island, dotted.
        painter.rect_filled(pad, 16.0, fill);
        painter.rect_stroke(pad, 16.0, edge, egui::StrokeKind::Inside);
        let mut y = pad.top() + 18.0;
        while y < pad.bottom() - 10.0 {
            let mut x = pad.left() + 18.0;
            while x < pad.right() - 10.0 {
                painter.circle_filled(egui::pos2(x, y), 1.4, Color32::from_white_alpha(55));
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
            painter.rect_filled(pill, 4.0, Color32::from_white_alpha(if held { 220 } else { 130 }));
        }
        // The hint, closable with its ×.
        if !self.hint_dismissed {
            painter.text(
                pad.left_top() + Vec2::new(14.0, 10.0),
                egui::Align2::LEFT_TOP,
                "Kopp: katt · dupla kopp+húz: húzás/keret · BAL tartva: húzás · JOBB tartva: pie · 2 ujj: jobb katt / zoom",
                egui::FontId::proportional(11.5),
                Color32::from_white_alpha(170),
            );
            let close = self.hint_close(screen).center();
            for (a, b) in [(Vec2::new(-6.0, -6.0), Vec2::new(6.0, 6.0)), (Vec2::new(6.0, -6.0), Vec2::new(-6.0, 6.0))] {
                painter.line_segment([close + a, close + b], Stroke::new(2.0, Color32::from_white_alpha(200)));
            }
        }
        // The button island.
        painter.rect_filled(island, 14.0, fill);
        painter.rect_stroke(island, 14.0, edge, egui::StrokeKind::Inside);
        for (role, rect) in Self::btn_rows(island) {
            let (label, lit) = match role {
                Role::Grip => ("GOMBOK", false),
                Role::Bal => ("BAL", self.bal_held),
                Role::Jobb => ("JOBB", self.jobb_held),
                Role::Ctrl => ("CTRL", self.ctrl),
                Role::Shift => ("SHIFT", self.shift),
                _ => ("", false),
            };
            if role == Role::Grip {
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), Color32::from_white_alpha(160));
                continue;
            }
            let bg = if lit { Color32::from_rgb(124, 92, 246) } else { Color32::from_white_alpha(36) };
            painter.rect_filled(rect, 10.0, bg);
            painter.rect_stroke(rect, 10.0, edge, egui::StrokeKind::Inside);
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(14.0), Color32::WHITE);
        }
        // The macro island, with its ×; hidden, the MAKRÓ chip above the pad instead.
        if self.macro_shown {
            let island = self.macro_island(screen);
            painter.rect_filled(island, 14.0, fill);
            painter.rect_stroke(island, 14.0, edge, egui::StrokeKind::Inside);
            for (role, rect) in Self::macro_rows(island) {
                if role == Role::MacroGrip {
                    painter.text(
                        egui::pos2(rect.center().x - 10.0, rect.center().y),
                        egui::Align2::CENTER_CENTER,
                        "MAKRÓ",
                        egui::FontId::proportional(11.0),
                        Color32::from_white_alpha(160),
                    );
                    let close = Self::macro_close(island).center();
                    for (a, b) in [(Vec2::new(-5.0, -5.0), Vec2::new(5.0, 5.0)), (Vec2::new(5.0, -5.0), Vec2::new(-5.0, 5.0))] {
                        painter.line_segment([close + a, close + b], Stroke::new(2.0, Color32::from_white_alpha(200)));
                    }
                    continue;
                }
                let Role::Macro(slot) = role else { continue };
                let held = self.fingers.iter().any(|f| f.role == role);
                let bg = if held { Color32::from_rgb(124, 92, 246) } else { Color32::from_white_alpha(36) };
                painter.rect_filled(rect, 10.0, bg);
                painter.rect_stroke(rect, 10.0, edge, egui::StrokeKind::Inside);
                let label = macro_def(self.macros.get(usize::from(slot)).copied().unwrap_or(0)).0;
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(12.5), Color32::WHITE);
            }
        } else {
            let chip = self.macro_chip_rect(screen);
            painter.rect_filled(chip, 10.0, fill);
            painter.rect_stroke(chip, 10.0, edge, egui::StrokeKind::Inside);
            painter.text(chip.center(), egui::Align2::CENTER_CENTER, "MAKRÓ", egui::FontId::proportional(12.0), Color32::from_white_alpha(210));
        }
        // The LAPTOP chip, lit while the laptop layout is on.
        let chip = self.laptop_chip_rect(screen);
        painter.rect_filled(chip, 10.0, if self.laptop { Color32::from_rgb(124, 92, 246) } else { fill });
        painter.rect_stroke(chip, 10.0, edge, egui::StrokeKind::Inside);
        painter.text(chip.center(), egui::Align2::CENTER_CENTER, "LAPTOP", egui::FontId::proportional(12.0), Color32::WHITE);
        // The sensitivity chip, and its panel while open.
        let chip = self.chip_rect(screen);
        painter.rect_filled(chip, 10.0, fill);
        painter.rect_stroke(chip, 10.0, edge, egui::StrokeKind::Inside);
        painter.text(
            chip.center(),
            egui::Align2::CENTER_CENTER,
            format!("{:.2}×", self.gain),
            egui::FontId::proportional(13.0),
            Color32::from_white_alpha(210),
        );
        if self.sens_open {
            let (panel, track) = self.sens_panel(screen);
            painter.rect_filled(panel, 12.0, fill);
            painter.rect_stroke(panel, 12.0, edge, egui::StrokeKind::Inside);
            painter.text(
                panel.left_top() + Vec2::new(16.0, 8.0),
                egui::Align2::LEFT_TOP,
                format!("Érzékenység {:.2}×", self.gain),
                egui::FontId::proportional(13.0),
                Color32::from_white_alpha(220),
            );
            let share = (self.gain - GAIN_RANGE.0) / (GAIN_RANGE.1 - GAIN_RANGE.0);
            let knob = egui::pos2(track.left() + share * track.width(), track.center().y);
            painter.rect_filled(Rect::from_center_size(track.center(), Vec2::new(track.width(), 6.0)), 3.0, Color32::from_white_alpha(70));
            painter.circle_filled(knob, 11.0, Color32::WHITE);
        }
        // The cursor: a white halo under the accent ring, so it reads on any model colour,
        // with the latched modifiers named beside it.
        if let Some(cursor) = self.cursor {
            let accent = ctx.global_style().visuals.selection.stroke.color;
            painter.circle_stroke(cursor, 15.0, Stroke::new(3.5, Color32::from_white_alpha(200)));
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
            let badge = match (self.ctrl, self.shift) {
                (true, true) => "CTRL+SHIFT",
                (true, false) => "CTRL",
                (false, true) => "SHIFT",
                (false, false) => "",
            };
            if !badge.is_empty() {
                painter.text(
                    cursor + Vec2::new(20.0, 14.0),
                    egui::Align2::LEFT_TOP,
                    badge,
                    egui::FontId::proportional(12.0),
                    Color32::from_rgb(170, 150, 255),
                );
            }
        }
    }

    /// The pie at the cursor while JOBB's long press holds it: six slices clockwise from
    /// the top, the pointed one lit, KERES in the centre.
    fn draw_pie(&self, painter: &egui::Painter, ctx: &egui::Context) {
        let Some(pie) = &self.pie else { return };
        let accent = ctx.global_style().visuals.selection.stroke.color;
        let step = std::f32::consts::TAU / PIE_SLICES.len() as f32;
        for (index, (label, _)) in PIE_SLICES.iter().enumerate() {
            let mid = -std::f32::consts::FRAC_PI_2 + index as f32 * step;
            let mut points = vec![pie.centre];
            for i in 0..=8 {
                let angle = mid - step / 2.0 + step * i as f32 / 8.0;
                points.push(pie.centre + Vec2::angled(angle) * PIE_R);
            }
            let lit = pie.selected == Some(index);
            let fill = if lit { accent } else { Color32::from_rgba_unmultiplied(16, 20, 28, 190) };
            painter.add(egui::Shape::convex_polygon(points, fill, Stroke::new(1.5, Color32::from_white_alpha(120))));
            painter.text(
                pie.centre + Vec2::angled(mid) * (PIE_R * 0.68),
                egui::Align2::CENTER_CENTER,
                *label,
                egui::FontId::proportional(13.0),
                Color32::WHITE,
            );
        }
        let centre_fill = if pie.selected.is_none() && !pie.left_centre { accent } else { Color32::from_rgba_unmultiplied(16, 20, 28, 220) };
        painter.circle_filled(pie.centre, PIE_CENTRE, centre_fill);
        painter.circle_stroke(pie.centre, PIE_CENTRE, Stroke::new(1.5, Color32::from_white_alpha(140)));
        painter.text(pie.centre, egui::Align2::CENTER_CENTER, "KERES", egui::FontId::proportional(11.0), Color32::WHITE);
    }

    /// The PAD toggle: a miniature of the pad island, with a green light while on.
    fn draw_toggle(&self, painter: &egui::Painter, screen: Rect) {
        let rect = self.toggle_rect(screen);
        painter.rect_filled(rect, 12.0, Color32::from_rgba_unmultiplied(16, 20, 28, 170));
        painter.rect_stroke(rect, 12.0, Stroke::new(1.0, Color32::from_white_alpha(90)), egui::StrokeKind::Inside);
        let mut y = rect.top() + 12.0;
        while y < rect.bottom() - 6.0 {
            let mut x = rect.left() + 12.0;
            while x < rect.right() - 6.0 {
                painter.circle_filled(egui::pos2(x, y), 1.3, Color32::from_white_alpha(60));
                x += 14.0;
            }
            y += 14.0;
        }
        let ring = rect.center() + Vec2::new(-14.0, 0.0);
        painter.circle_stroke(ring, 8.0, Stroke::new(2.0, Color32::WHITE));
        painter.circle_filled(ring, 1.8, Color32::WHITE);
        painter.text(rect.center() + Vec2::new(4.0, 0.0), egui::Align2::LEFT_CENTER, "PAD", egui::FontId::proportional(14.0), Color32::WHITE);
        if self.enabled {
            painter.circle_filled(rect.right_top() + Vec2::new(-10.0, 10.0), 4.0, Color32::from_rgb(80, 220, 120));
        }
    }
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

/// The stored macro slots: four catalogue indices, each taken modulo the catalogue so a
/// stored index from a longer catalogue still lands on a macro. `None` for anything that is
/// not four numbers.
fn parsed_macros(value: &str) -> Option<[u8; 4]> {
    let mut slots = [0u8; 4];
    let mut parts = value.trim().split(',');
    for slot in &mut slots {
        *slot = parts.next()?.trim().parse::<u8>().ok()? % MACRO_COUNT;
    }
    parts.next().is_none().then_some(slots)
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
        Touchpad::macro_rows(pad.macro_island(SCREEN)).iter().find(|(r, _)| *r == role).map(|(_, rect)| rect.center()).unwrap_or_default()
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

    /// BAL held while the pad slides is a drag from empty space too: the press goes out where
    /// the cursor is, the slide moves it, BAL's lift releases; the pad finger's own lift after
    /// that clicks nothing. JOBB presses and releases the secondary button at the cursor.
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
        assert!(events.is_empty(), "the pad lift after BAL clicks nothing: {events:?}");
        let jobb = row(&pad, Role::Jobb);
        let mut events = vec![touch(3, TouchPhase::Start, jobb)];
        pad.process(&mut events, SCREEN, 2.0);
        assert!(events.is_empty(), "JOBB's press waits for the gesture: {events:?}");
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
        // Turning off while a BAL drag is held lets go and drops the pointer.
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
        pad.macros = [4, 5, 6, 12];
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
        assert_eq!(restored.macros, [4, 5, 6, 12]);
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
        assert!(restored.macro_shown && !restored.laptop && restored.macros == [0, 1, 2, 3]);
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
        // Long press cycles UNDO to REDO and fires nothing on lift.
        let mut events = vec![touch(2, TouchPhase::Start, slot0)];
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 2.0 + MACRO_HOLD + 0.05);
        assert!(events.is_empty(), "{events:?}");
        assert_eq!(pad.macros[0], 1);
        let mut events = vec![touch(2, TouchPhase::End, slot0)];
        pad.process(&mut events, SCREEN, 2.7);
        assert!(events.is_empty(), "the cycling lift fires nothing: {events:?}");
        assert_eq!(pad.take_haptics(), [Haptic::Latch]);
        // The × hides, the chip brings it back.
        let close = Touchpad::macro_close(pad.macro_island(SCREEN)).center();
        let mut events = vec![touch(3, TouchPhase::Start, close), touch(3, TouchPhase::End, close)];
        pad.process(&mut events, SCREEN, 3.0);
        assert!(!pad.macro_shown);
        let chip = pad.macro_chip_rect(SCREEN).center();
        let mut events = vec![touch(4, TouchPhase::Start, chip), touch(4, TouchPhase::End, chip)];
        pad.process(&mut events, SCREEN, 3.2);
        assert!(pad.macro_shown);
    }

    /// JOBB held still opens the pie with no right-click sent; sliding to a slice and
    /// lifting runs it, lifting in the centre runs KERES, and going out and back cancels.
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
        // Centre lift: KERES.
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
        // Sliding JOBB before the hold is a right-drag instead.
        let mut events = vec![touch(4, TouchPhase::Start, jobb), touch(4, TouchPhase::Move, jobb + Vec2::new(40.0, 0.0))];
        pad.process(&mut events, SCREEN, 4.0);
        assert!(pad.jobb_held && pad.pie.is_none());
        assert!(events.iter().any(|e| matches!(e, Event::PointerButton { button: PointerButton::Secondary, pressed: true, .. })));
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
}
