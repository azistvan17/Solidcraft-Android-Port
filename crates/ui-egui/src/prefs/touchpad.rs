//! Touchpad settings (Android fork feature, issue #17), shown on the Pen & Touch
//! page: the on-screen touchpad's own settings live in Preferences, not in a
//! separate mod menu. The Android shell owns the values; it publishes them into
//! egui's temp data each frame and applies edits this section marks `changed`.

use std::sync::{Arc, Mutex};

/// The touchpad settings the Pen & Touch page edits.
#[derive(Clone, Copy, Debug)]
pub struct TouchpadPrefs {
    pub opacity: f32,
    pub gain: f32,
    pub pad_preset: u8,
    pub magnifier: bool,
    pub magnifier_delay: f32,
    pub haptics: bool,
    pub laptop: bool,
    pub profile_auto: bool,
    /// Macro board dock: 0 floating, 1 left, 2 right.
    pub macro_dock: u8,
    /// Touch UI (experimental): hide ribbon/panels, thumb zones, no CTRL/SHIFT.
    pub touch_ui: bool,
    /// The page edited a value; the shell applies it and clears this.
    pub changed: bool,
}

impl Default for TouchpadPrefs {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            gain: 1.6,
            pad_preset: 1,
            magnifier: true,
            magnifier_delay: 0.5,
            haptics: true,
            laptop: false,
            profile_auto: true,
            macro_dock: 0,
            touch_ui: false,
            changed: false,
        }
    }
}

/// The shared cell the shell and this section pass values through.
pub type TouchpadPrefsCell = Arc<Mutex<TouchpadPrefs>>;

fn cell(ctx: &egui::Context) -> TouchpadPrefsCell {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_insert_with(egui::Id::unique("sc_touchpad_prefs"), || Arc::new(Mutex::new(TouchpadPrefs::default()))).clone()
    })
}

/// The shell's handle on the shared cell, for publishing and applying values.
pub fn shared(ctx: &egui::Context) -> TouchpadPrefsCell {
    cell(ctx)
}

/// Whether Touch UI is on (the Android shell publishes it each frame; on
/// desktop the cell never changes from its default, so this stays false).
pub fn touch_ui(ctx: &egui::Context) -> bool {
    cell(ctx).lock().map(|prefs| prefs.touch_ui).unwrap_or(false)
}

/// The Touchpad section of the Pen & Touch page. Plain egui controls, English
/// labels (the fork's touchpad UI is English by the tester's choice).
pub(super) fn section(ui: &mut egui::Ui) {
    let cell = cell(ui.ctx());
    let Ok(mut prefs) = cell.lock() else { return };
    ui.separator();
    ui.heading("Touchpad");
    ui.label("On-screen touchpad islands: opacity, sensitivity and behaviour.");
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Touchpad opacity");
        changed |= ui
            .add(egui::Slider::new(&mut prefs.opacity, 0.2..=1.0).step_by(0.05).custom_formatter(|value, _| format!("{:.0}%", value * 100.0)))
            .changed();
    });
    ui.horizontal(|ui| {
        ui.label("Sensitivity");
        changed |= ui.add(egui::Slider::new(&mut prefs.gain, 0.7..=2.4).step_by(0.05)).changed();
    });
    ui.horizontal(|ui| {
        ui.label("Pad size");
        for (preset, label) in [(0u8, "Small"), (1, "Medium"), (2, "Large")] {
            if ui.selectable_label(prefs.pad_preset == preset, label).clicked() {
                prefs.pad_preset = preset;
                changed = true;
            }
        }
    });
    changed |= ui.checkbox(&mut prefs.magnifier, "Cursor magnifier").changed();
    ui.horizontal(|ui| {
        ui.label("Magnifier delay");
        changed |= ui.add(egui::Slider::new(&mut prefs.magnifier_delay, 0.25..=1.0).step_by(0.05).suffix(" s")).changed();
    });
    changed |= ui.checkbox(&mut prefs.touch_ui, "Touch UI (experimental)").changed();
    ui.label("Full-canvas model: ribbon and panels hidden, thumb zones (BACK/UNDO, MULTI/CMDS), left-edge swipe is Back, no CTRL/SHIFT. Turn off here to return.");
    changed |= ui.checkbox(&mut prefs.haptics, "Haptics").changed();
    changed |= ui.checkbox(&mut prefs.laptop, "Laptop mode").changed();
    changed |= ui.checkbox(&mut prefs.profile_auto, "Macro profile follows sketch/model").changed();
    ui.horizontal(|ui| {
        ui.label("Macro board");
        for (dock, label) in [(0u8, "Floating"), (1, "Left"), (2, "Right")] {
            if ui.selectable_label(prefs.macro_dock == dock, label).clicked() {
                prefs.macro_dock = dock;
                changed = true;
            }
        }
    });
    if changed {
        prefs.changed = true;
    }
}
