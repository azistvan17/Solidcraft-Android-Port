//! Touchpad settings (Android fork feature, issue #17), shown on the Pen & Touch
//! page: the on-screen touchpad's own settings live in Preferences, not in a
//! separate mod menu. The Android shell owns the values; it publishes them into
//! egui's temp data each frame and applies edits this section marks `changed`.

use std::sync::{Arc, Mutex};

/// The touchpad settings the Pen & Touch page edits.
#[derive(Clone, Debug)]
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
    /// Macro toolbar, published by the shell: per profile (model, sketch) the
    /// locked recent row's labels and the nine customizable slots' labels.
    pub macro_recent: [Vec<String>; 2],
    pub macro_slots: [Vec<String>; 2],
    /// Every assignable entry for the section's picker:
    /// (encoded slot, label, group). Published once by the shell.
    pub macro_catalogue: Vec<(String, String, String)>,
    /// The section assigned or cleared (`empty`) one customizable slot:
    /// (profile, slot, encoded). The shell applies and clears it.
    pub macro_edit: Option<(usize, usize, String)>,
    /// The section reset one profile's customizable slots.
    pub macro_reset: Option<usize>,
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
            macro_recent: [Vec::new(), Vec::new()],
            macro_slots: [Vec::new(), Vec::new()],
            macro_catalogue: Vec::new(),
            macro_edit: None,
            macro_reset: None,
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

/// The Macro toolbar editor's own state: which profile tab is showing, and
/// the command picker while it is open for one slot.
#[derive(Clone, Default)]
struct MacroToolbarUi {
    profile: usize,
    picker: Option<(usize, usize)>,
    filter: String,
}

/// The Macro toolbar editor under the Touchpad settings: per profile, the
/// locked recent row (the board's fixed top row) and the nine customizable
/// slots below it, each Change (searchable picker: every key chord and app
/// command) or Clear, plus Reset to defaults. The same slots a long press
/// on the board itself assigns.
fn macro_toolbar(ui: &mut egui::Ui, prefs: &mut TouchpadPrefs) {
    ui.separator();
    ui.heading("Macro toolbar");
    ui.label("The macro board's top row is fixed to each profile's three most recent commands. The nine below are yours to assign, separately for MODEL and SKETCH; a long press on the board assigns them too.");
    let id = egui::Id::unique("sc_macro_toolbar_ui");
    let mut state: MacroToolbarUi = ui.ctx().data_mut(|data| data.get_temp_mut_or_insert_with(id, MacroToolbarUi::default).clone());
    ui.horizontal(|ui| {
        for (profile, label) in [(0usize, "MODEL"), (1, "SKETCH")] {
            if ui.selectable_label(state.profile == profile, label).clicked() {
                state.profile = profile;
                state.picker = None;
            }
        }
    });
    let profile = state.profile.min(1);
    ui.horizontal(|ui| {
        ui.label("Recent (fixed):");
        for label in prefs.macro_recent[profile].iter().take(3) {
            let _ = ui.add_enabled(false, egui::Button::new(short(label)));
        }
        if prefs.macro_recent[profile].is_empty() {
            ui.label("(the shell has not published the board yet)");
        }
    });
    let slots = prefs.macro_slots[profile].clone();
    egui::Grid::new("sc_macro_slots").num_columns(3).spacing([8.0, 8.0]).show(ui, |ui| {
        for (slot, label) in slots.iter().enumerate() {
            ui.vertical(|ui| {
                let _ = ui.add_enabled(false, egui::Button::new(short(label)));
                ui.horizontal(|ui| {
                    if ui.small_button("Change").clicked() {
                        state.picker = Some((profile, slot));
                        state.filter.clear();
                    }
                    if ui.small_button("Clear").clicked() {
                        prefs.macro_edit = Some((profile, slot, "empty".to_string()));
                        prefs.changed = true;
                    }
                });
            });
            if slot % 3 == 2 {
                ui.end_row();
            }
        }
    });
    if ui.button("Reset to defaults").clicked() {
        prefs.macro_reset = Some(profile);
        prefs.changed = true;
        state.picker = None;
    }
    if let Some((pick_profile, pick_slot)) = state.picker {
        ui.separator();
        ui.heading("Choose command");
        ui.horizontal(|ui| {
            ui.label("Search");
            ui.text_edit_singleline(&mut state.filter);
            if ui.button("Cancel").clicked() {
                state.picker = None;
            }
        });
        let filter = state.filter.to_lowercase();
        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            for (encoded, label, group) in &prefs.macro_catalogue {
                if !filter.is_empty() && !label.to_lowercase().contains(&filter) && !group.to_lowercase().contains(&filter) {
                    continue;
                }
                if ui.button(format!("{label} \u{b7} {group}")).clicked() {
                    prefs.macro_edit = Some((pick_profile, pick_slot, encoded.clone()));
                    prefs.changed = true;
                    state.picker = None;
                }
            }
        });
    }
    ui.ctx().data_mut(|data| {
        data.insert_temp(id, state);
    });
}

/// A slot label trimmed for a button.
fn short(label: &str) -> String {
    let trimmed: String = label.chars().take(18).collect();
    if trimmed.chars().count() < label.chars().count() { format!("{trimmed}\u{2026}") } else { trimmed }
}

/// The Touchpad section of the Pen & Touch page. Plain egui controls, English
/// labels (the fork's touchpad UI is English by the tester's choice). With
/// `scroll` (the pad-edge settings button opened Preferences) the page
/// scrolls so this section is at the top.
pub(super) fn section(ui: &mut egui::Ui, scroll: bool) {
    let section = ui.scope(|ui| {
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
        macro_toolbar(ui, &mut prefs);
    });
    if scroll {
        ui.scroll_to_rect(egui::Rect::from_min_size(section.response.rect.min, egui::vec2(1.0, 1.0)), Some(egui::Align::Min));
    }
}
