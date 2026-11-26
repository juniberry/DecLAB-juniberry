// made by CasualArclamp
//! The trunk-tracking workspace page.
//!
//! Shown instead of the band when the user opens it from the top bar. It
//! lists the systems the store knows and, for the selected one, the
//! talkgroups and radios heard, each editable: a follow star (inherit,
//! always, never), a priority, a lockout, and the system's follow rules.
//! The store is mutated in place; the caller saves it when this returns
//! `dirty`.

use declab_trunk::{FollowChoice, FollowMode, SystemKey, SystemRecord, TrunkStore};
use eframe::egui::{self, Color32, RichText, Ui};

use crate::panels::{AMBER, GREEN, RED};

const GREY: Color32 = Color32::from_gray(154);
const TEXT: Color32 = Color32::from_gray(230);

/// How recent a grant must be to count a talkgroup/radio as live (seconds).
/// Matches the follow controller's active-call window (hang + 2 s).
const LIVE_S: f64 = 6.0;

/// The workspace's tabs.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum TrunkTab {
    #[default]
    Talkgroups,
    Radios,
    History,
    Signalling,
}

/// The workspace's UI state: whether it is open and which system is selected.
#[derive(Default)]
pub struct TrunkPage {
    pub open: bool,
    pub selected: Option<SystemKey>,
    /// Free-text filter over the talkgroup/radio tables.
    pub search: String,
    /// Show only records whose call is currently on the air.
    pub live_only: bool,
    /// Talkgroups and radios whose call is being recorded right now.
    pub recording_tgs: std::collections::BTreeSet<u32>,
    pub recording_radios: std::collections::BTreeSet<u32>,
    /// Talkgroups and radios whose call is being heard right now (a follower
    /// is locked and decoding their audio).
    pub active_tgs: std::collections::BTreeSet<u32>,
    pub active_radios: std::collections::BTreeSet<u32>,
    pub tab: TrunkTab,
    /// A one-line status from the last import/export.
    pub notice: Option<String>,
    /// A system awaiting deletion confirmation.
    pub confirm_delete: Option<SystemKey>,
}

impl TrunkPage {
    /// Draw the page. `now` is the current stream time (seconds) for the
    /// live/ago columns. Returns `(close, dirty)`: whether the user asked to
    /// close it, and whether any record or rule changed and needs saving.
    pub fn show(&mut self, ui: &mut Ui, store: &mut TrunkStore, now: f64) -> (bool, bool) {
        let mut close = false;
        let mut dirty = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Close").clicked() {
                close = true;
            }
            ui.label(RichText::new("Trunking").strong().size(18.0));
            ui.label(RichText::new(format!("{} system(s)", store.systems.len())).color(GREY));
        });
        ui.separator();
        if store.systems.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new("no control channel locked yet").color(GREY));
            ui.label(
                RichText::new(
                    "Tune a P25 (later DMR, NXDN, TETRA) control channel: the systems, \
                     talkgroups and radios it reveals appear here. Star a talkgroup or \
                     radio to follow it.",
                )
                .color(GREY)
                .size(12.0),
            );
            return (close, false);
        }
        // The selected system, defaulting to the most recently seen.
        if self.selected.as_ref().is_none_or(|k| !store.systems.contains_key(k)) {
            self.selected = store
                .systems
                .iter()
                .max_by(|a, b| a.1.last_seen.total_cmp(&b.1.last_seen))
                .map(|(k, _)| k.clone());
        }
        let selected = self.selected.clone();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(220.0, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical().id_salt("trunk_systems").show(ui, |ui| {
                        for (k, s) in &store.systems {
                            let on = selected.as_ref() == Some(k);
                            let label = if s.system_name.is_empty() {
                                format!("{} · {}", s.protocol.label(), k)
                            } else {
                                s.system_name.clone()
                            };
                            let text = RichText::new(label).color(if s.locked { GREEN } else { GREY });
                            if ui.selectable_label(on, text).clicked() {
                                self.selected = Some(k.clone());
                            }
                        }
                    });
                },
            );
            ui.separator();
            if let Some(key) = selected.clone() {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ui.available_height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        {
                            let Some(sys) = store.systems.get_mut(&key) else { return };
                            dirty |= system_header(ui, sys);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.tab, TrunkTab::Talkgroups, "Talkgroups");
                            ui.selectable_value(&mut self.tab, TrunkTab::Radios, "Radios");
                            ui.selectable_value(&mut self.tab, TrunkTab::History, "History");
                            ui.selectable_value(&mut self.tab, TrunkTab::Signalling, "Signalling");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Import CSV").clicked() {
                                    if let Some(sys) = store.systems.get_mut(&key) {
                                        if let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file() {
                                            match std::fs::read_to_string(&path) {
                                                Ok(text) => match declab_trunk::csv::import(sys, &text) {
                                                    Ok(n) => {
                                                        dirty = true;
                                                        self.notice = Some(format!("imported {n} records"));
                                                    }
                                                    Err(e) => self.notice = Some(format!("import failed: {e}")),
                                                },
                                                Err(e) => self.notice = Some(format!("read failed: {e}")),
                                            }
                                        }
                                    }
                                }
                                if ui.button("Export CSV").clicked() {
                                    if let Some(sys) = store.systems.get(&key) {
                                        if let Some(path) = rfd::FileDialog::new()
                                            .set_file_name(format!("{}.csv", key.file_stem()))
                                            .add_filter("CSV", &["csv"])
                                            .save_file()
                                        {
                                            if let Err(e) = std::fs::write(&path, declab_trunk::csv::export(sys)) {
                                                self.notice = Some(format!("export failed: {e}"));
                                            } else {
                                                self.notice = Some("exported".into());
                                            }
                                        }
                                    }
                                }
                                if ui.button("Delete").clicked() {
                                    self.confirm_delete = Some(key.clone());
                                }
                            });
                        });
                        if let Some(n) = &self.notice {
                            ui.label(RichText::new(n.as_str()).color(GREY).size(12.0));
                        }
                        ui.separator();
                        match self.tab {
                            TrunkTab::Talkgroups => {
                                let Some(sys) = store.systems.get_mut(&key) else { return };
                                let search = self.search.clone();
                                let live_only = self.live_only;
                                search_box(ui, &mut self.search, &mut self.live_only);
                                egui::ScrollArea::vertical().id_salt("trunk_table").show(ui, |ui| {
                                    dirty |= talkgroups(ui, sys, &search, now, live_only, &self.recording_tgs, &self.active_tgs);
                                });
                            }
                            TrunkTab::Radios => {
                                let Some(sys) = store.systems.get_mut(&key) else { return };
                                let search = self.search.clone();
                                let live_only = self.live_only;
                                search_box(ui, &mut self.search, &mut self.live_only);
                                egui::ScrollArea::vertical().id_salt("trunk_table").show(ui, |ui| {
                                    dirty |= radios(ui, sys, &search, now, live_only, &self.recording_radios, &self.active_radios);
                                });
                            }
                            TrunkTab::History => {
                                history(ui, &*store, &key);
                            }
                            TrunkTab::Signalling => {
                                signalling(ui, &*store, &key);
                            }
                        }
                    },
                );
            }
        });
        // Confirm and perform a system deletion.
        if let Some(key) = self.confirm_delete.clone() {
            let name = store
                .systems
                .get(&key)
                .map(|s| if s.system_name.is_empty() { key.to_string() } else { s.system_name.clone() })
                .unwrap_or_else(|| key.to_string());
            let mut do_delete = false;
            let modal = egui::Modal::new(egui::Id::new("delete_system")).show(ui.ctx(), |ui| {
                ui.label(RichText::new("Delete system?").strong());
                ui.label(format!("{name} and its records will be removed."));
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        do_delete = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_delete = None;
                    }
                });
            });
            if modal.should_close() {
                self.confirm_delete = None;
            }
            if do_delete {
                store.systems.remove(&key);
                if self.selected.as_ref() == Some(&key) {
                    self.selected = None;
                }
                self.confirm_delete = None;
                self.notice = Some(format!("deleted {name}"));
                let _ = declab_trunk::persist::file(&key).and_then(|p| std::fs::remove_file(p).ok());
            }
        }
        (close, dirty)
    }
}

/// The follow star: cycles inherit → always → never.
fn follow_button(ui: &mut Ui, choice: &mut FollowChoice) -> bool {
    let (label, colour) = match choice {
        FollowChoice::Inherit => ("☆", GREY),
        FollowChoice::Always => ("★", AMBER),
        FollowChoice::Never => ("⊘", GREY),
    };
    let tip = match choice {
        FollowChoice::Inherit => "follow: inherit (click for always)",
        FollowChoice::Always => "follow: always (click for never)",
        FollowChoice::Never => "follow: never (click to inherit)",
    };
    let mut changed = false;
    if ui
        .button(RichText::new(label).color(colour))
        .on_hover_text(tip)
        .clicked()
    {
        *choice = match choice {
            FollowChoice::Inherit => FollowChoice::Always,
            FollowChoice::Always => FollowChoice::Never,
            FollowChoice::Never => FollowChoice::Inherit,
        };
        changed = true;
    }
    changed
}

/// The record toggle: whether a followed call on this record is recorded to a
/// WAV. `active` is true while that call is actually being written.
fn record_button(ui: &mut Ui, record: &mut bool, active: bool) -> bool {
    let (label, colour) = if active {
        ("●", RED)
    } else if *record {
        ("⏺", AMBER)
    } else {
        ("○", GREY)
    };
    let tip = if active {
        "recording now"
    } else if *record {
        "recording (click to stop)"
    } else {
        "record calls (click to start)"
    };
    let mut changed = false;
    if ui
        .button(RichText::new(label).color(colour))
        .on_hover_text(tip)
        .clicked()
    {
        *record = !*record;
        changed = true;
    }
    changed
}

/// Whether a record was granted within the live window.
fn is_live(now: f64, last: f64) -> bool {
    (0.0..LIVE_S).contains(&(now - last))
}

/// The id cell, green (with a dot) while the record is live.
fn id_cell(ui: &mut Ui, id: u32, live: bool, encrypted: bool) {
    let (text, colour) = if live {
        (format!("● {id}"), GREEN)
    } else if encrypted {
        (id.to_string(), GREY)
    } else {
        (id.to_string(), TEXT)
    };
    ui.label(RichText::new(text).color(colour));
}

fn system_header(ui: &mut Ui, sys: &mut SystemRecord) -> bool {
    let mut dirty = false;
    let title = if sys.system_name.is_empty() { sys.protocol.label() } else { sys.system_name.as_str() };
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).color(AMBER).strong());
        ui.label(RichText::new(format!("· {}", sys.key)).color(GREY).size(12.0));
    });
    let mut detail = String::new();
    if let Some(w) = sys.wacn {
        detail.push_str(&format!("WACN {w:05X}"));
    }
    if let Some(s) = sys.system_id {
        detail.push_str(&format!(" · system {s:03X}"));
    }
    if let Some(r) = sys.rfss {
        detail.push_str(&format!(" · RFSS {r}"));
    }
    if let Some(s) = sys.site {
        detail.push_str(&format!(" · site {s}"));
    }
    if let Some(n) = sys.nac {
        detail.push_str(&format!(" · NAC {n:03X}"));
    }
    if sys.control_hz != 0.0 {
        detail.push_str(&format!(" · {:.4} MHz", sys.control_hz / 1e6));
    }
    ui.label(RichText::new(if detail.is_empty() { "no identity yet".into() } else { detail }).color(GREY).size(12.0));
    let state = if sys.locked { "locked" } else { "not locked" };
    ui.label(RichText::new(state).color(if sys.locked { GREEN } else { GREY }).size(12.0));
    ui.separator();
    // Follow rules for this system.
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("follow").color(GREY).size(12.0));
        let before = sys.rules.mode;
        egui::ComboBox::from_id_salt("trunk_mode")
            .selected_text(mode_label(sys.rules.mode))
            .show_ui(ui, |ui| {
                for m in [FollowMode::Off, FollowMode::All, FollowMode::Selected] {
                    ui.selectable_value(&mut sys.rules.mode, m, mode_label(m));
                }
            });
        if sys.rules.mode != before {
            dirty = true;
        }
        dirty |= ui.checkbox(&mut sys.rules.follow_private, "private calls").changed();
        dirty |= ui.checkbox(&mut sys.rules.follow_encrypted, "encrypted").changed();
        dirty |= ui.checkbox(&mut sys.rules.emergency_always, "emergency always").changed();
        dirty |= ui.checkbox(&mut sys.rules.preempt, "preempt lower priority").changed();
        ui.label(RichText::new("followers").color(GREY).size(12.0));
        dirty |= ui
            .add(egui::DragValue::new(&mut sys.rules.max_followers).range(1..=8).speed(0.1))
            .changed();
        ui.label(RichText::new("hang s").color(GREY).size(12.0));
        dirty |= ui
            .add(egui::DragValue::new(&mut sys.rules.hang_s).range(1.0..=30.0).speed(0.1))
            .changed();
    });
    // A linear LPCN→frequency plan, used to resolve DMR Tier III grants whose
    // channel is given as a logical number rather than a frequency.
    let mut base_mhz = sys.band_plan.base_hz / 1e6;
    let mut step_khz = sys.band_plan.step_hz / 1e3;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("band plan").color(GREY).size(12.0));
        ui.label(RichText::new("base MHz").color(GREY).size(12.0));
        let b = ui
            .add(egui::DragValue::new(&mut base_mhz).range(0.0..=2000.0).speed(0.001).suffix(" MHz"))
            .changed();
        ui.label(RichText::new("step kHz").color(GREY).size(12.0));
        let s = ui
            .add(egui::DragValue::new(&mut step_khz).range(0.0..=200.0).speed(0.1).suffix(" kHz"))
            .changed();
        if b || s {
            sys.band_plan.base_hz = base_mhz * 1e6;
            sys.band_plan.step_hz = step_khz * 1e3;
            dirty = true;
        }
    });
    dirty
}

fn mode_label(m: FollowMode) -> &'static str {
    match m {
        FollowMode::Off => "off",
        FollowMode::All => "all",
        FollowMode::Selected => "selected",
    }
}

/// The name cell: an inline editor whose hint is the OTA alias (or a fallback
/// like "TG 4001") when the user has not named it. Returns whether it changed.
fn name_cell(ui: &mut Ui, name: &mut String, alias: &str, fallback: &str, width: f32) -> bool {
    let hint = if alias.is_empty() { fallback.to_string() } else { alias.to_string() };
    let resp = ui.add(egui::TextEdit::singleline(name).hint_text(hint).desired_width(width));
    let resp = if !alias.is_empty() && !name.is_empty() {
        resp.on_hover_text(format!("OTA alias: {alias}"))
    } else {
        resp
    };
    resp.changed()
}

/// A sortable column header; clicking cycles the sort order.
fn sort_head(ui: &mut Ui, label: &str, col: usize, by: &mut (usize, bool)) {
    let mark = if by.0 == col { if by.1 { " ▲" } else { " ▼" } } else { "" };
    let text = RichText::new(format!("{label}{mark}")).color(if by.0 == col { AMBER } else { GREY }).size(12.0);
    if ui
        .add(egui::Label::new(text).sense(egui::Sense::click()))
        .on_hover_text("sort")
        .clicked()
    {
        *by = if by.0 == col { (col, !by.1) } else { (col, false) };
    }
}

/// The name column header: sortable, plus a drag handle to resize it.
fn name_head(ui: &mut Ui, col: usize, by: &mut (usize, bool), width: &mut f32) -> bool {
    let mut dirty = false;
    ui.horizontal(|ui| {
        sort_head(ui, "name", col, by);
        let resp = ui
            .add(egui::Label::new(RichText::new("⇔").color(GREY)).sense(egui::Sense::drag()))
            .on_hover_text("drag to resize the name column");
        if resp.dragged() {
            *width = (*width + resp.drag_delta().x).clamp(90.0, 600.0);
            dirty = true;
        }
    });
    dirty
}

/// A plain (non-sortable) header cell.
fn plain_head(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).color(GREY).size(12.0));
}

/// The name shown for sorting: user name, else OTA alias, else the fallback.
fn shown(name: &str, alias: &str, fallback: &str) -> String {
    if !name.is_empty() {
        name.to_string()
    } else if !alias.is_empty() {
        alias.to_string()
    } else {
        fallback.to_string()
    }
}

fn talkgroups(ui: &mut Ui, sys: &mut SystemRecord, search: &str, now: f64, live_only: bool, recording: &std::collections::BTreeSet<u32>, active: &std::collections::BTreeSet<u32>) -> bool {
    let mut dirty = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Talkgroups").color(AMBER));
        ui.label(RichText::new(format!("{} heard", sys.talkgroups.len())).color(GREY).size(12.0));
    });
    if sys.talkgroups.is_empty() {
        ui.label(RichText::new("none yet").color(GREY));
        return false;
    }
    egui::Grid::new("trunk_talkgroups").striped(true).spacing(egui::vec2(12.0, 2.0)).show(ui, |ui| {
        let sort_id = ui.id().with(("trunk_sort", "talkgroups"));
        let mut by = ui.data(|d| d.get_temp::<(usize, bool)>(sort_id)).unwrap_or((5, false));
        plain_head(ui, "");
        sort_head(ui, "TG", 1, &mut by);
        dirty |= name_head(ui, 2, &mut by, &mut sys.name_width);
        plain_head(ui, "tags");
        plain_head(ui, "notes");
        sort_head(ui, "P", 3, &mut by);
        sort_head(ui, "radios", 4, &mut by);
        sort_head(ui, "last", 5, &mut by);
        plain_head(ui, "");
        plain_head(ui, "🔇");
        plain_head(ui, "⏺");
        ui.end_row();
        let name_width = sys.name_width;
        let needle = search.to_lowercase();
        let mut rows: Vec<_> = sys
            .talkgroups
            .values_mut()
            .filter(|r| {
                (!live_only || is_live(now, r.last_seen))
                    && (needle.is_empty()
                        || r.id.to_string().contains(&needle)
                        || r.name.to_lowercase().contains(&needle)
                        || r.alias.to_lowercase().contains(&needle)
                        || r.tags.to_lowercase().contains(&needle)
                        || r.notes.to_lowercase().contains(&needle))
            })
            .collect();
        rows.sort_by(|a, b| {
            let (a, b) = (&**a, &**b);
            let o = match by.0 {
                1 => a.id.cmp(&b.id),
                2 => shown(&a.name, &a.alias, &a.id.to_string()).cmp(&shown(&b.name, &b.alias, &b.id.to_string())),
                3 => b.priority.cmp(&a.priority),
                4 => b.radios_seen.len().cmp(&a.radios_seen.len()),
                _ => b.last_seen.total_cmp(&a.last_seen),
            };
            if by.1 { o.reverse() } else { o }
        });
        for r in rows {
            dirty |= follow_button(ui, &mut r.follow);
            id_cell(ui, r.id, active.contains(&r.id) || is_live(now, r.last_seen), r.encrypted);
            dirty |= name_cell(ui, &mut r.name, &r.alias, &r.id.to_string(), name_width);
            dirty |= ui.add(egui::TextEdit::singleline(&mut r.tags).hint_text("tags").desired_width(90.0)).changed();
            dirty |= ui.add(egui::TextEdit::singleline(&mut r.notes).hint_text("notes").desired_width(120.0)).changed();
            dirty |= ui.add(egui::DragValue::new(&mut r.priority).range(0..=9).speed(0.1)).changed();
            ui.label(r.radios_seen.len().to_string());
            ui.label(crate::panels::clock((now - r.last_seen).max(0.0)));
            ui.label(if r.encrypted { "🔒" } else { "" });
            dirty |= ui.checkbox(&mut r.lockout, "").on_hover_text("lock out").changed();
            dirty |= record_button(ui, &mut r.record, recording.contains(&r.id));
            ui.end_row();
        }
        ui.data_mut(|d| d.insert_temp(sort_id, by));
    });
    dirty
}

fn radios(ui: &mut Ui, sys: &mut SystemRecord, search: &str, now: f64, live_only: bool, recording: &std::collections::BTreeSet<u32>, active: &std::collections::BTreeSet<u32>) -> bool {
    let mut dirty = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Radios").color(AMBER));
        ui.label(RichText::new(format!("{} heard", sys.radios.len())).color(GREY).size(12.0));
    });
    if sys.radios.is_empty() {
        ui.label(RichText::new("none yet").color(GREY));
        return false;
    }
    egui::Grid::new("trunk_radios").striped(true).spacing(egui::vec2(12.0, 2.0)).show(ui, |ui| {
        let sort_id = ui.id().with(("trunk_sort", "radios"));
        let mut by = ui.data(|d| d.get_temp::<(usize, bool)>(sort_id)).unwrap_or((5, false));
        plain_head(ui, "");
        sort_head(ui, "radio", 1, &mut by);
        dirty |= name_head(ui, 2, &mut by, &mut sys.name_width);
        plain_head(ui, "tags");
        plain_head(ui, "notes");
        sort_head(ui, "P", 3, &mut by);
        sort_head(ui, "last TG", 4, &mut by);
        sort_head(ui, "last", 5, &mut by);
        plain_head(ui, "");
        plain_head(ui, "🔇");
        plain_head(ui, "⏺");
        ui.end_row();
        let name_width = sys.name_width;
        let needle = search.to_lowercase();
        let mut rows: Vec<_> = sys
            .radios
            .values_mut()
            .filter(|r| {
                (!live_only || is_live(now, r.last_seen))
                    && (needle.is_empty()
                        || r.id.to_string().contains(&needle)
                        || r.name.to_lowercase().contains(&needle)
                        || r.alias.to_lowercase().contains(&needle)
                        || r.tags.to_lowercase().contains(&needle)
                        || r.notes.to_lowercase().contains(&needle))
            })
            .collect();
        rows.sort_by(|a, b| {
            let (a, b) = (&**a, &**b);
            let o = match by.0 {
                1 => a.id.cmp(&b.id),
                2 => shown(&a.name, &a.alias, &a.id.to_string()).cmp(&shown(&b.name, &b.alias, &b.id.to_string())),
                3 => b.priority.cmp(&a.priority),
                4 => b.group.cmp(&a.group),
                _ => b.last_seen.total_cmp(&a.last_seen),
            };
            if by.1 { o.reverse() } else { o }
        });
        for r in rows {
            dirty |= follow_button(ui, &mut r.follow);
            id_cell(ui, r.id, active.contains(&r.id) || is_live(now, r.last_seen), r.encrypted);
            dirty |= name_cell(ui, &mut r.name, &r.alias, &r.id.to_string(), name_width);
            dirty |= ui.add(egui::TextEdit::singleline(&mut r.tags).hint_text("tags").desired_width(90.0)).changed();
            dirty |= ui.add(egui::TextEdit::singleline(&mut r.notes).hint_text("notes").desired_width(120.0)).changed();
            dirty |= ui.add(egui::DragValue::new(&mut r.priority).range(0..=9).speed(0.1)).changed();
            ui.label(r.group.map_or(String::new(), |g| format!("TG {g}")));
            ui.label(crate::panels::clock((now - r.last_seen).max(0.0)));
            ui.label(if r.encrypted { "🔒" } else { "" });
            dirty |= ui.checkbox(&mut r.lockout, "").on_hover_text("lock out").changed();
            dirty |= record_button(ui, &mut r.record, recording.contains(&r.id));
            ui.end_row();
        }
        ui.data_mut(|d| d.insert_temp(sort_id, by));
    });
    dirty
}

/// The free-text search box over the current table.
fn search_box(ui: &mut Ui, search: &mut String, live_only: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("search").color(GREY).size(12.0));
        ui.add(
            egui::TextEdit::singleline(search)
                .hint_text("name, TG or radio")
                .desired_width(220.0),
        );
        ui.checkbox(live_only, "live only");
    });
}

/// The session call log for one system, newest first.
fn history(ui: &mut Ui, store: &TrunkStore, key: &SystemKey) {
    let entries: Vec<_> = store.history.iter().filter(|e| &e.system == key).collect();
    ui.horizontal(|ui| {
        ui.label(RichText::new("History").color(AMBER));
        ui.label(RichText::new(format!("{} calls this session", entries.len())).color(GREY).size(12.0));
    });
    if entries.is_empty() {
        ui.label(RichText::new("no calls yet").color(GREY));
        return;
    }
    egui::Grid::new("trunk_history").striped(true).spacing(egui::vec2(12.0, 2.0)).show(ui, |ui| {
        plain_head(ui, "time");
        plain_head(ui, "kind");
        plain_head(ui, "TG");
        plain_head(ui, "src");
        plain_head(ui, "tgt");
        plain_head(ui, "channel");
        plain_head(ui, "freq");
        plain_head(ui, "");
        ui.end_row();
        for e in entries.iter().rev() {
            ui.label(RichText::new(crate::panels::clock(e.at_s.max(0.0))).color(GREY));
            ui.label(kind_label(e.kind));
            ui.label(e.group.map_or(String::new(), |g| g.to_string()));
            ui.label(e.source.map_or(String::new(), |s| s.to_string()));
            ui.label(e.target.map_or(String::new(), |t| t.to_string()));
            ui.label(if e.raw.is_empty() { String::new() } else { e.raw.clone() });
            ui.label(e.hz.map_or(String::new(), |h| format!("{:.4} MHz", h / 1e6)));
            let mut flags = String::new();
            if e.encrypted {
                flags.push('🔒');
            }
            if e.emergency {
                flags.push('!');
            }
            ui.label(flags);
            ui.end_row();
        }
    });
}

fn kind_label(kind: declab_api::GrantKind) -> &'static str {
    use declab_api::GrantKind;
    match kind {
        GrantKind::GroupVoice => "group",
        GrantKind::PrivateVoice => "private",
        GrantKind::GroupData => "gdata",
        GrantKind::PrivateData => "pdata",
        GrantKind::Emergency => "emerg",
        GrantKind::Telephone => "phone",
        GrantKind::Broadcast => "bcast",
        GrantKind::Other => "other",
    }
}

/// The session's control-channel signalling log for one system, newest first.
fn signalling(ui: &mut Ui, store: &TrunkStore, key: &SystemKey) {
    let entries: Vec<_> = store.signals.iter().filter(|e| &e.system == key).collect();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Signalling").color(AMBER));
        ui.label(RichText::new(format!("{} messages this session", entries.len())).color(GREY).size(12.0));
    });
    if entries.is_empty() {
        ui.label(RichText::new("no control-channel messages yet").color(GREY));
        return;
    }
    egui::Grid::new("trunk_signalling").striped(true).spacing(egui::vec2(12.0, 2.0)).show(ui, |ui| {
        plain_head(ui, "time");
        plain_head(ui, "message");
        plain_head(ui, "raw");
        ui.end_row();
        for e in entries.iter().rev() {
            ui.label(RichText::new(crate::panels::clock(e.at_s.max(0.0))).color(GREY));
            ui.label(&e.text);
            let hex = if e.raw.is_empty() {
                String::new()
            } else {
                e.raw.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
            };
            ui.label(RichText::new(hex).color(GREY).size(11.0));
            ui.end_row();
        }
    });
}
