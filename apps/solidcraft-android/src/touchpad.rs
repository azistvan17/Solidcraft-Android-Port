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
//! - hold BAL and slide on the pad: the same drag, with a real button held; JOBB right-clicks
//!   at the cursor (menu, Delete, end a tool);
//! - CTRL/SHIFT latch: clicks and drags carry the modifier (add/toggle selection) until tapped
//!   off or the pad is switched off;
//! - two-finger tap on the pad: a right-click at the cursor; two-finger slide: scroll (wheel)
//!   at the cursor, so the view zooms;
//! - the pad island resizes by its top and left handles; the button island moves by its GOMBOK
//!   grip and docks to the screen edges (double-tap the grip to put it back beside the pad).
//!
//! The islands eat their fingers' touch events (and the pointer events egui-winit makes of the
//! first finger) and put mouse events at the cursor in their place, before the app sees the
//! frame (`Shell::raw_input_hook`). The caller also drops the islands' fingers from the raw
//! pointer stream and spoils the multi-finger tap tracker, so an island gesture never also pans
//! the view, right-clicks where the fingers are, or undoes. Latched modifiers go out as
//! `Event::ModifiersChanged`, so the app reads them as held keys for the whole frame.

use egui::{Color32, Event, Modifiers, PointerButton, Pos2, Rect, Stroke, TouchId, TouchPhase, Vec2};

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

/// What a finger on the islands is holding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Pad,
    Bal,
    Jobb,
    Ctrl,
    Shift,
    Grip,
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
    /// JOBB holds a secondary press at the cursor.
    jobb_held: bool,
    /// The second tap is down and may become a drag once it slides.
    drag_armed: bool,
    /// A two-finger scroll is under way (its wheel Start is out).
    scrolling: bool,
    /// When the last tap on the pad lifted, for double-tap-drag.
    last_tap: Option<f64>,
    /// When the grip was last tapped, for the double-tap reset.
    last_grip_tap: Option<f64>,
    /// Latched modifiers; they go off with the pad.
    ctrl: bool,
    shift: bool,
    /// The modifiers last sent as `Event::ModifiersChanged`, so unlatching sends the clearing
    /// event egui needs (its frame modifiers otherwise persist across frames).
    frame_mods: Modifiers,
    /// The pad island's size as a share of the screen; kept across toggles.
    pad_height: f32,
    pad_width: f32,
    /// The button island's top-left once moved; `None` is beside the pad. Kept across toggles.
    btn_pos: Option<Pos2>,
    /// Cursor gain, and whether its slider is showing; both kept across toggles.
    gain: f32,
    sens_open: bool,
    /// The hint was closed with its ×; it stays closed for the session.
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
            jobb_held: false,
            drag_armed: false,
            scrolling: false,
            last_tap: None,
            last_grip_tap: None,
            ctrl: false,
            shift: false,
            frame_mods: Modifiers::NONE,
            pad_height: PAD_HEIGHT,
            pad_width: PAD_WIDTH,
            btn_pos: None,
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
    /// The pad island's rect: anchored bottom-right with an edge gap, its width capped so the
    /// button island still fits beside it with gaps.
    fn pad(&self, screen: Rect) -> Rect {
        let cap = (screen.width() - EDGE * 2.0 - GAP - BTN_W).max(120.0);
        let w = (screen.width() * self.pad_width).min(cap);
        let h = screen.height() * self.pad_height;
        Rect::from_min_size(egui::pos2(screen.right() - EDGE - w, screen.bottom() - EDGE - h), Vec2::new(w, h))
    }

    /// The button island's size.
    fn btn_size() -> Vec2 {
        Vec2::new(BTN_W, BTN_PAD * 2.0 + GRIP_H + MOUSE_H * 2.0 + SEP_H + MOD_H * 2.0 + BTN_GAP * 5.0)
    }

    /// The button island's rect: where it was left, or beside the pad, bottom-aligned.
    fn btn_island(&self, screen: Rect) -> Rect {
        let size = Self::btn_size();
        let pad = self.pad(screen);
        let home = egui::pos2((pad.left() - GAP - size.x).max(screen.left() + EDGE), screen.bottom() - EDGE - size.y);
        Rect::from_min_size(self.btn_pos.unwrap_or(home), size)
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
        [
            (Role::ResizeHeight, Rect::from_center_size(egui::pos2(pad.center().x, pad.top()), Vec2::new(110.0, 30.0))),
            (Role::ResizeWidth, Rect::from_center_size(egui::pos2(pad.left(), pad.center().y), Vec2::new(30.0, 110.0))),
        ]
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
        for (role, rect) in self.resize_zones(screen) {
            if rect.contains(pos) {
                return Some(role);
            }
        }
        if !self.hint_dismissed && self.hint_close(screen).contains(pos) {
            return Some(Role::HintClose);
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
            self.jobb_held = false;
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

    /// Rewrite one frame's input: the islands' fingers come out, mouse events at the cursor go
    /// in. `now` is seconds on any steady clock. True while an island holds a finger, so the
    /// caller spoils the multi-finger taps and keeps frames coming.
    pub fn process(&mut self, events: &mut Vec<Event>, screen: Rect, now: f64) -> bool {
        self.screen = Some(screen);
        let cursor = *self.cursor.get_or_insert_with(|| egui::pos2(screen.center().x, screen.top() + screen.height() * 0.35));
        self.cursor = Some(cursor.clamp(screen.min, screen.max));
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
                self.slide(id, pos, screen, out);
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
        let grab = pos - self.btn_island(screen).min;
        match role {
            Role::Pad => {
                if self.pad_fingers() == 0 {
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
                    if let Some(cursor) = self.cursor {
                        out.push(Event::PointerMoved(cursor));
                        out.push(button(cursor, PointerButton::Primary, true, self.modifiers()));
                    }
                }
            }
            Role::Jobb => {
                if !self.jobb_held {
                    self.jobb_held = true;
                    if let Some(cursor) = self.cursor {
                        out.push(Event::PointerMoved(cursor));
                        out.push(button(cursor, PointerButton::Secondary, true, self.modifiers()));
                    }
                }
            }
            Role::Ctrl => self.ctrl = !self.ctrl,
            Role::Shift => self.shift = !self.shift,
            Role::SensSlider => self.set_gain_at(screen, pos),
            _ => {}
        }
        self.fingers.push(Finger { id, role, landed: pos, at: pos, strayed: 0.0, grab });
    }

    /// A finger on the islands slid to `pos`.
    fn slide(&mut self, id: TouchId, pos: Pos2, screen: Rect, out: &mut Vec<Event>) {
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
                    self.move_cursor(delta * self.gain, screen, out);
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
            Role::Grip => {
                let size = Self::btn_size();
                let min = screen.min + Vec2::splat(4.0);
                let max = screen.max - size - Vec2::splat(4.0);
                self.btn_pos = Some((pos - grab).clamp(min, max.max(min)));
            }
            Role::ResizeHeight => {
                let pad = self.pad(screen);
                self.pad_height = ((pad.bottom() - pos.y) / screen.height()).clamp(PAD_HEIGHT_RANGE.0, PAD_HEIGHT_RANGE.1);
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
        let moved = (cursor + delta).clamp(screen.min, screen.max);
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
                if self.jobb_held {
                    self.jobb_held = false;
                    if let Some(cursor) = self.cursor {
                        out.push(button(cursor, PointerButton::Secondary, false, self.modifiers()));
                    }
                }
            }
            Role::Grip => {
                if tap {
                    if self.last_grip_tap.is_some_and(|t| now - t <= DOUBLE_TAP_TIME) {
                        self.btn_pos = None;
                        self.last_grip_tap = None;
                    } else {
                        self.last_grip_tap = Some(now);
                    }
                } else if let Some(at) = self.btn_pos {
                    self.btn_pos = Some(docked(at, screen, Self::btn_size()));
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
    fn click(&self, button_kind: PointerButton, out: &mut Vec<Event>) {
        if let Some(cursor) = self.cursor {
            out.push(Event::PointerMoved(cursor));
            out.push(button(cursor, button_kind, true, self.modifiers()));
            out.push(button(cursor, button_kind, false, self.modifiers()));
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
        }
        self.draw_toggle(&painter, screen);
    }

    fn draw_islands(&self, painter: &egui::Painter, ctx: &egui::Context, screen: Rect) {
        let fill = Color32::from_rgba_unmultiplied(16, 20, 28, 150);
        let edge = Stroke::new(1.0, Color32::from_white_alpha(90));
        let pad = self.pad(screen);
        let island = self.btn_island(screen);
        // The dock preview while the grip drags the button island near an edge.
        if self.fingers.iter().any(|f| f.role == Role::Grip && f.strayed > TAP_SLOP)
            && let Some(at) = self.btn_pos
        {
            let target = docked(at, screen, Self::btn_size());
            if target != at {
                painter.rect_stroke(
                    Rect::from_min_size(target, Self::btn_size()),
                    14.0,
                    Stroke::new(2.0, Color32::from_rgb(80, 220, 120)),
                    egui::StrokeKind::Inside,
                );
            }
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
                "Kopp: katt · dupla kopp+húz: húzás/keret · BAL tartva: húzás · 2 ujj: jobb katt / zoom",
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
        let cursor = egui::pos2(400.0 + 50.0 * DEFAULT_GAIN, 210.0 - 25.0 * DEFAULT_GAIN);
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
        let dragged = cursor + Vec2::new(30.0 * DEFAULT_GAIN, 0.0);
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
        let dragged = cursor + Vec2::new(40.0 * DEFAULT_GAIN, 10.0 * DEFAULT_GAIN);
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
        assert_eq!(events, vec![Event::PointerMoved(dragged), button(dragged, PointerButton::Secondary, true, Modifiers::NONE)]);
        let mut events = vec![touch(3, TouchPhase::End, jobb)];
        pad.process(&mut events, SCREEN, 2.1);
        assert_eq!(events, vec![button(dragged, PointerButton::Secondary, false, Modifiers::NONE)]);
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

    /// The hint's × dismisses it for the session; after that the corner is pad again.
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
}
