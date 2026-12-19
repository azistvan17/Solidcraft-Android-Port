//! An on-screen touchpad (fork feature, issue #17): with it on, the bottom of the screen is a
//! laptop-style pad. A finger sliding on the pad moves a cursor over the model above it, so a
//! point can be picked precisely without the finger covering it; the rest of the screen keeps
//! its normal touch behaviour.
//!
//! Gestures on the pad:
//! - slide one finger: the cursor follows, faster than the finger ([`GAIN`]);
//! - tap: a primary click at the cursor (select, place a point, …);
//! - double-tap and hold the second tap down, then slide: drag at the cursor;
//! - two-finger tap: a right-click at the cursor (menu, Delete, end a tool);
//! - two-finger slide: scroll (wheel) at the cursor, so the view zooms.
//!
//! The pad eats its fingers' touch events (and the pointer events egui-winit makes of the first
//! finger) and puts mouse events at the cursor in their place, before the app sees the frame
//! (`Shell::raw_input_hook`). The caller also drops the pad's fingers from the raw pointer
//! stream and spoils the multi-finger tap tracker, so a pad gesture never also pans the view,
//! right-clicks where the fingers are, or undoes.

use egui::{Color32, Event, Modifiers, PointerButton, Pos2, Rect, Stroke, TouchId, TouchPhase, Vec2};

/// How much of the screen's height the pad takes, from the bottom.
const PAD_HEIGHT: f32 = 0.42;
/// Cursor points per finger point.
const GAIN: f32 = 1.6;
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
const TOGGLE: Vec2 = Vec2::new(64.0, 52.0);

/// One finger on the pad.
struct Finger {
    id: TouchId,
    /// Where it landed and where it is now, in points.
    landed: Pos2,
    at: Pos2,
    /// The furthest it has strayed from where it landed, in points.
    strayed: f32,
}

/// The touchpad's state between frames.
pub struct Touchpad {
    enabled: bool,
    /// Where the cursor is, in points; set once the screen's size is known.
    cursor: Option<Pos2>,
    /// The screen as last seen, for the pad's rect and clamping the cursor.
    screen: Option<Rect>,
    /// The fingers on the pad now, first first.
    fingers: Vec<Finger>,
    /// When the current gesture's first finger landed, and the most fingers it has had.
    gesture_start: f64,
    gesture_peak: usize,
    /// A primary press is held at the cursor (double-tap-drag).
    dragging: bool,
    /// The second tap is down and may become a drag once it slides.
    drag_armed: bool,
    /// A two-finger scroll is under way (its wheel Start is out).
    scrolling: bool,
    /// When the last tap on the pad lifted, for double-tap-drag.
    last_tap: Option<f64>,
    /// The touch egui-winit is making pointer events of (the first one down), if any.
    pointer_touch: Option<TouchId>,
    /// That touch was the pad's and has lifted: drop its trailing pointer events.
    suppress_pointer: bool,
    /// Mouse events the toggle left for the next frame's input.
    pending: Vec<Event>,
    /// The pad fingers seen in the last processed batch, by id, for the caller to drop from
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
            dragging: false,
            drag_armed: false,
            scrolling: false,
            last_tap: None,
            pointer_touch: None,
            suppress_pointer: false,
            pending: Vec::new(),
            batch: Vec::new(),
        }
    }
}

impl Touchpad {
    /// The pad's rect on `screen`: the bottom [`PAD_HEIGHT`] of it, full width, so either
    /// thumb reaches it and a half-open foldable keeps the model on the top half.
    fn pad(screen: Rect) -> Rect {
        Rect::from_min_max(egui::pos2(screen.left(), screen.bottom() - screen.height() * PAD_HEIGHT), screen.max)
    }

    /// The toggle's rect: above the pad's top-right corner, in the same place on or off.
    fn toggle_rect(screen: Rect) -> Rect {
        let pad = Self::pad(screen);
        Rect::from_min_size(egui::pos2(screen.right() - TOGGLE.x - 12.0, pad.top() - TOGGLE.y - 12.0), TOGGLE)
    }

    /// Turn the pad on or off. Turning it off mid-drag lets the press go first; turning it on
    /// puts the pointer at the cursor, so the pick under it highlights at once.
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
            if self.dragging {
                self.dragging = false;
                if let Some(cursor) = self.cursor {
                    self.pending.push(button(cursor, PointerButton::Primary, false));
                }
            }
            self.fingers.clear();
            self.drag_armed = false;
            self.scrolling = false;
            self.pending.push(Event::PointerGone);
        }
    }

    /// The pad fingers in the last batch [`Touchpad::process`] saw, by touch id.
    pub fn batch_fingers(&self) -> &[u64] {
        &self.batch
    }

    /// Rewrite one frame's input: the pad's fingers come out, mouse events at the cursor go in.
    /// `now` is seconds on any steady clock. True while the pad holds a finger, so the caller
    /// spoils the multi-finger taps and keeps frames coming.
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
                    if !self.pointer_is_pads() {
                        out.push(event);
                    }
                    if gone {
                        self.suppress_pointer = false;
                    }
                }
                Event::PointerButton { button: PointerButton::Primary, .. } if self.pointer_is_pads() => {}
                _ => out.push(event),
            }
        }
        *events = out;
        !self.fingers.is_empty()
    }

    /// Whether egui-winit's pointer events right now belong to a finger on the pad.
    fn pointer_is_pads(&self) -> bool {
        self.suppress_pointer || self.pointer_touch.is_some_and(|id| self.fingers.iter().any(|f| f.id == id))
    }

    /// One touch event: the pad's own are eaten and acted on, the rest pass through.
    fn touch(&mut self, event: Event, screen: Rect, now: f64, out: &mut Vec<Event>) {
        let Event::Touch { id, phase, pos, .. } = event else { return };
        let ours = self.fingers.iter().any(|f| f.id == id);
        match phase {
            TouchPhase::Start => {
                if self.pointer_touch.is_none() {
                    self.pointer_touch = Some(id);
                }
                if self.enabled && self.fingers.len() < 3 && Self::pad(screen).contains(pos) {
                    if self.fingers.is_empty() {
                        self.gesture_start = now;
                        self.gesture_peak = 0;
                        self.scrolling = false;
                        self.drag_armed = self.last_tap.is_some_and(|t| now - t <= DOUBLE_TAP_TIME) && !self.dragging;
                    } else {
                        self.drag_armed = false;
                    }
                    self.fingers.push(Finger { id, landed: pos, at: pos, strayed: 0.0 });
                    self.gesture_peak = self.gesture_peak.max(self.fingers.len());
                    self.batch.push(id.0);
                } else {
                    out.push(event);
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
                self.lift(id, pos, phase == TouchPhase::Cancel, now, out);
            }
            _ => {
                if matches!(phase, TouchPhase::End | TouchPhase::Cancel) && self.pointer_touch == Some(id) {
                    self.pointer_touch = None;
                }
                out.push(event);
            }
        }
    }

    /// A pad finger slid to `pos`.
    fn slide(&mut self, id: TouchId, pos: Pos2, screen: Rect, out: &mut Vec<Event>) {
        let Some(finger) = self.fingers.iter_mut().find(|f| f.id == id) else { return };
        let delta = pos - finger.at;
        finger.at = pos;
        finger.strayed = finger.strayed.max(finger.landed.distance(pos));
        let strayed = finger.strayed;
        match self.fingers.len() {
            1 => {
                if self.drag_armed && strayed > DRAG_SLOP && !self.dragging {
                    self.dragging = true;
                    self.drag_armed = false;
                    if let Some(cursor) = self.cursor {
                        out.push(Event::PointerMoved(cursor));
                        out.push(button(cursor, PointerButton::Primary, true));
                    }
                }
                self.move_cursor(delta * GAIN, screen, out);
            }
            // Two fingers scroll: the wheel at the cursor, the content following the fingers
            // (natural scrolling), averaged over the two.
            2 if strayed > TAP_SLOP => {
                if !self.scrolling {
                    self.scrolling = true;
                    out.push(wheel(Vec2::ZERO, TouchPhase::Start));
                }
                out.push(wheel(delta / 2.0, TouchPhase::Move));
            }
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

    /// A pad finger lifted (or was cancelled) at `pos`: the gesture's click, if it was a tap.
    fn lift(&mut self, id: TouchId, pos: Pos2, cancelled: bool, now: f64, out: &mut Vec<Event>) {
        if let Some(finger) = self.fingers.iter_mut().find(|f| f.id == id) {
            finger.strayed = finger.strayed.max(finger.landed.distance(pos));
        }
        let strayed = self.fingers.iter().map(|f| f.strayed).fold(0.0, f32::max);
        self.fingers.retain(|f| f.id != id);
        if !self.fingers.is_empty() {
            return;
        }
        // The gesture is over.
        let held = now - self.gesture_start;
        if self.scrolling {
            self.scrolling = false;
            out.push(wheel(Vec2::ZERO, TouchPhase::End));
        } else if self.dragging {
            self.dragging = false;
            if let Some(cursor) = self.cursor {
                out.push(button(cursor, PointerButton::Primary, false));
            }
            self.last_tap = None;
        } else if !cancelled {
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

    /// A click of `button` at the cursor.
    fn click(&self, button_kind: PointerButton, out: &mut Vec<Event>) {
        if let Some(cursor) = self.cursor {
            out.push(Event::PointerMoved(cursor));
            out.push(button(cursor, button_kind, true));
            out.push(button(cursor, button_kind, false));
        }
    }

    /// Draw the toggle, and while on, the pad and the cursor, over the app. The toggle's tap
    /// turns the pad on or off.
    pub fn draw(&mut self, ctx: &egui::Context) {
        let screen = ctx.content_rect();
        self.screen = Some(screen);
        if self.enabled {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("sc_touchpad")));
            let pad = Self::pad(screen);
            painter.rect_filled(pad, 0.0, Color32::from_rgba_unmultiplied(16, 20, 28, 96));
            painter.line_segment([pad.left_top(), pad.right_top()], Stroke::new(1.5, Color32::from_white_alpha(140)));
            painter.text(
                pad.left_top() + Vec2::new(12.0, 8.0),
                egui::Align2::LEFT_TOP,
                "TOUCHPAD · tap: click · double-tap-drag: drag · two-finger tap: right-click · two-finger slide: zoom",
                egui::FontId::proportional(12.0),
                Color32::from_white_alpha(170),
            );
            if let Some(cursor) = self.cursor {
                let accent = ctx.global_style().visuals.selection.stroke.color;
                // A white halo under the accent ring, so the cursor reads on any model colour.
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
            }
        }
        let label = if self.enabled { "PAD ✓" } else { "PAD" };
        let area = egui::Area::new(egui::Id::unique("sc_touchpad_toggle"))
            .order(egui::Order::Foreground)
            .fixed_pos(Self::toggle_rect(screen).min)
            .show(ctx, |ui| ui.add(egui::Button::new(label).selected(self.enabled).min_size(TOGGLE)));
        if area.inner.clicked() {
            self.set_enabled(!self.enabled);
        }
    }
}

/// A mouse button event at `pos`.
fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
}

/// A wheel event of `delta` points in `phase`.
fn wheel(delta: Vec2, phase: TouchPhase) -> Event {
    Event::MouseWheel { source: egui::MouseWheelSource::Unknown, unit: egui::MouseWheelUnit::Point, delta, modifiers: Modifiers::NONE, phase }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(800.0, 600.0));
    /// On the pad (which starts at y = 348).
    const PAD: Pos2 = egui::pos2(400.0, 500.0);

    fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(id), phase, pos, force: None }
    }

    /// A finger down on the pad as egui-winit reports the first finger: touch, pointer move,
    /// primary press.
    fn down(id: u64, pos: Pos2) -> Vec<Event> {
        vec![touch(id, TouchPhase::Start, pos), Event::PointerMoved(pos), button(pos, PointerButton::Primary, true)]
    }

    /// And its lift: touch end, primary release, pointer gone.
    fn up(id: u64, pos: Pos2) -> Vec<Event> {
        vec![touch(id, TouchPhase::End, pos), button(pos, PointerButton::Primary, false), Event::PointerGone]
    }

    fn on() -> Touchpad {
        let mut pad = Touchpad::default();
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 0.0);
        pad.set_enabled(true);
        pad.process(&mut Vec::new(), SCREEN, 0.0);
        pad
    }

    /// Sliding on the pad moves the cursor by the gain and nothing of the finger reaches the
    /// app; a tap then clicks where the cursor is.
    #[test]
    fn slide_moves_the_cursor_and_tap_clicks_there() {
        let mut pad = on();
        let start = pad.cursor;
        assert_eq!(start, Some(egui::pos2(400.0, 210.0)));
        let mut events = down(1, PAD);
        assert!(pad.process(&mut events, SCREEN, 1.0));
        assert!(events.is_empty(), "the finger's own events are eaten: {events:?}");
        assert_eq!(pad.batch_fingers(), [1]);
        let mut events = vec![touch(1, TouchPhase::Move, PAD + Vec2::new(50.0, -25.0)), Event::PointerMoved(PAD + Vec2::new(50.0, -25.0))];
        pad.process(&mut events, SCREEN, 1.1);
        let cursor = egui::pos2(400.0 + 50.0 * GAIN, 210.0 - 25.0 * GAIN);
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
            vec![Event::PointerMoved(cursor), button(cursor, PointerButton::Primary, true), button(cursor, PointerButton::Primary, false)]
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
            vec![Event::PointerMoved(cursor), button(cursor, PointerButton::Secondary, true), button(cursor, PointerButton::Secondary, false)]
        );
        // Slid down together: a scroll, no click.
        let mut events = down(3, PAD);
        events.push(touch(4, TouchPhase::Start, PAD + Vec2::new(60.0, 0.0)));
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = vec![touch(3, TouchPhase::Move, PAD + Vec2::new(0.0, 40.0)), touch(4, TouchPhase::Move, PAD + Vec2::new(60.0, 40.0))];
        pad.process(&mut events, SCREEN, 2.1);
        assert_eq!(
            events,
            vec![wheel(Vec2::ZERO, TouchPhase::Start), wheel(Vec2::new(0.0, 20.0), TouchPhase::Move), wheel(Vec2::new(0.0, 20.0), TouchPhase::Move)]
        );
        let mut events = up(3, PAD + Vec2::new(0.0, 40.0));
        events.insert(0, touch(4, TouchPhase::End, PAD + Vec2::new(60.0, 40.0)));
        pad.process(&mut events, SCREEN, 2.2);
        assert_eq!(events, vec![wheel(Vec2::ZERO, TouchPhase::End)]);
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
        let dragged = cursor + Vec2::new(30.0 * GAIN, 0.0);
        assert_eq!(events, vec![Event::PointerMoved(cursor), button(cursor, PointerButton::Primary, true), Event::PointerMoved(dragged)]);
        let mut events = up(2, PAD + Vec2::new(30.0, 0.0));
        pad.process(&mut events, SCREEN, 1.6);
        assert_eq!(events, vec![button(dragged, PointerButton::Primary, false)]);
    }

    /// Off, or outside the pad, touches pass through untouched; turning off mid-drag releases.
    #[test]
    fn off_and_outside_pass_through() {
        let mut pad = Touchpad::default();
        let mut events = down(1, PAD);
        assert!(!pad.process(&mut events, SCREEN, 0.0));
        assert_eq!(events.len(), 3);
        let mut events = up(1, PAD);
        pad.process(&mut events, SCREEN, 0.1);
        assert_eq!(events.len(), 3);
        // On, but the finger lands above the pad: the app's own touch.
        let mut pad = on();
        let above = egui::pos2(400.0, 100.0);
        let mut events = down(2, above);
        assert!(!pad.process(&mut events, SCREEN, 1.0));
        assert_eq!(events.len(), 3);
        let mut events = up(2, above);
        pad.process(&mut events, SCREEN, 1.1);
        assert_eq!(events.len(), 3);
        // Turning off while a drag is held lets go and drops the pointer.
        let mut events = down(3, PAD);
        pad.process(&mut events, SCREEN, 2.0);
        let mut events = up(3, PAD);
        pad.process(&mut events, SCREEN, 2.1);
        let mut events = down(4, PAD);
        pad.process(&mut events, SCREEN, 2.3);
        let mut events = vec![touch(4, TouchPhase::Move, PAD + Vec2::new(30.0, 0.0))];
        pad.process(&mut events, SCREEN, 2.4);
        pad.set_enabled(false);
        let mut events = Vec::new();
        pad.process(&mut events, SCREEN, 2.5);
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
