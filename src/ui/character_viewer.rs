//! The Characters page: the player classes and the NPCs in a list to pick
//! from, with the picked one's model and numbers beside it.

use crate::characters::{act_label, Catalog, Npc, Player};
use crate::ui::monster_viewer::{grid, pair, section, short_path, tag};
use eframe::egui::{self, RichText};
use std::sync::Arc;

const ROW_HEIGHT: f32 = 34.0;
/// Lines shown before the rest are folded away.
const LINES_SHOWN: usize = 12;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Players,
    Npcs,
}

/// What a click on the page asks for.
#[derive(Default)]
pub struct CharacterActions {
    /// A game file to open.
    pub open: Option<String>,
    /// A table row to show: the table's name and the row.
    pub open_row: Option<(&'static str, usize)>,
}

/// The one picked, to draw.
pub enum Picked<'a> {
    Player(&'a Player),
    Npc(&'a Npc),
}

impl Picked<'_> {
    /// The `.ao` it is drawn with.
    pub fn object(&self) -> Option<&str> {
        match self {
            Picked::Player(p) => (!p.object.is_empty()).then_some(p.object.as_str()),
            Picked::Npc(n) => n.object.as_deref(),
        }
    }
}

/// The NPC list's filters, as last worked out.
type NpcFilter = (String, Option<i64>, bool, bool, bool, bool);

#[derive(Default)]
pub struct CharacterPage {
    catalog: Option<Result<Arc<Catalog>, String>>,
    loading: Option<std::sync::mpsc::Receiver<Result<Catalog, String>>>,
    /// The index (by address) and game the catalog was read for.
    read_for: Option<(usize, bool)>,
    pub tab: Tab,
    filter: String,
    act: Option<i64>,
    show_undrawn: bool,
    show_placeholders: bool,
    /// Each place an NPC stands rather than one row per person and model.
    every_row: bool,
    /// NPCs the filters keep, by catalog position, worked out when they change.
    shown: Vec<usize>,
    shown_for: Option<NpcFilter>,
    acts: Vec<i64>,
    /// The picked class and NPC, by catalog position.
    pub player: Option<usize>,
    pub npc: Option<usize>,
}

impl CharacterPage {
    /// Whether the catalog must be read again for this index and game; drops the old one when so.
    pub fn needs_reading(&mut self, key: (usize, bool)) -> bool {
        if self.read_for == Some(key) {
            return false;
        }
        *self = Self { filter: std::mem::take(&mut self.filter), tab: self.tab, ..Self::default() };
        self.read_for = Some(key);
        true
    }

    pub fn start(&mut self, rx: std::sync::mpsc::Receiver<Result<Catalog, String>>) {
        self.loading = Some(rx);
    }

    /// Takes the catalog when the worker sends it: the tables, then again with each NPC's model and lines.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.loading else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        match rx.try_recv() {
            Ok(read) => {
                if let Ok(catalog) = &read {
                    let mut acts: Vec<i64> = catalog.npcs.iter().map(|n| n.act).collect();
                    acts.sort();
                    acts.dedup();
                    self.acts = acts;
                    if self.player.is_none() && !catalog.players.is_empty() {
                        self.player = Some(0);
                    }
                }
                self.catalog = Some(read.map(Arc::new));
                self.shown_for = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.loading = None;
                self.catalog = match self.catalog.take() {
                    None => Some(Err("Reading the character tables stopped with an error.".to_string())),
                    Some(Ok(catalog)) if !catalog.details_read && catalog.details_problem.is_none() => {
                        let mut catalog = (*catalog).clone();
                        catalog.details_problem = Some("Finding the NPCs' models stopped with an error.".to_string());
                        Some(Ok(Arc::new(catalog)))
                    }
                    kept => kept,
                };
            }
        }
    }

    pub fn catalog(&self) -> Option<&Result<Arc<Catalog>, String>> {
        self.catalog.as_ref()
    }

    fn ready(&self) -> Option<&Arc<Catalog>> {
        self.catalog.as_ref()?.as_ref().ok()
    }

    /// The one picked on the open tab.
    pub fn picked(&self) -> Option<Picked<'_>> {
        let catalog = self.ready()?;
        match self.tab {
            Tab::Players => catalog.players.get(self.player?).map(Picked::Player),
            Tab::Npcs => catalog.npcs.get(self.npc?).map(Picked::Npc),
        }
    }

    fn refilter(&mut self) {
        let key = (self.filter.to_lowercase(), self.act, self.show_undrawn, self.show_placeholders, self.every_row, self.ready().is_some_and(|c| c.details_read));
        if self.shown_for.as_ref() == Some(&key) {
            return;
        }
        let Some(catalog) = self.ready().cloned() else { return };
        let words: Vec<&str> = key.0.split_whitespace().collect();
        // Before the models are known every row is kept, so the list is there while they are found.
        let known = catalog.details_read;
        let mut seen = std::collections::HashSet::new();
        let mut shown: Vec<usize> = catalog
            .npcs
            .iter()
            .enumerate()
            .filter(|(_, n)| self.show_placeholders || !n.is_placeholder())
            .filter(|(_, n)| self.show_undrawn || !known || n.object.is_some())
            .filter(|(_, n)| self.act.is_none_or(|a| a == n.act))
            .filter(|(_, n)| {
                let (name, id) = (n.name.to_lowercase(), n.id.to_lowercase());
                words.iter().all(|w| name.contains(w) || id.contains(w))
            })
            .map(|(i, _)| i)
            .collect();
        shown.sort_by(|&a, &b| {
            let (a, b) = (&catalog.npcs[a], &catalog.npcs[b]);
            a.label().to_lowercase().cmp(&b.label().to_lowercase()).then_with(|| a.act.cmp(&b.act)).then_with(|| a.id.cmp(&b.id))
        });
        // One row per person and model: the many rows the story places the same one with fold into the first.
        if !self.every_row && known {
            shown.retain(|&at| {
                let n = &catalog.npcs[at];
                n.object.is_none() || seen.insert((n.name.clone(), n.object.clone()))
            });
        }
        self.shown = shown;
        self.shown_for = Some(key);
    }

    /// The tabs and the list with its filters, in a left panel.
    pub fn list(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("character_list").resizable(true).default_size(300.0).show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Players, "Players");
                ui.selectable_value(&mut self.tab, Tab::Npcs, "NPCs");
            });
            ui.separator();
            match self.tab {
                Tab::Players => self.player_list(ui),
                Tab::Npcs => self.npc_list(ui),
            }
        });
    }

    fn player_list(&mut self, ui: &mut egui::Ui) {
        let Some(catalog) = self.ready().cloned() else { return };
        ui.label(crate::ui::components::hint(ui, &format!("{} classes", catalog.players.len())));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (at, p) in catalog.players.iter().enumerate() {
                let attributes = attribute_label(p);
                let under = format!("{} · {}", attributes, short_path(&p.id).trim_start_matches("Characters/"));
                if row(ui, &p.name, &under, self.player == Some(at)).on_hover_text(&p.id).clicked() {
                    self.player = Some(at);
                }
            }
        });
    }

    fn npc_list(&mut self, ui: &mut egui::Ui) {
        crate::ui::components::input::search_input(ui, &mut self.filter, "Name or id");
        ui.horizontal_wrapped(|ui| {
            let label = self.act.map(act_label).unwrap_or_else(|| "Any act".to_string());
            egui::ComboBox::from_id_salt("npc_act").selected_text(label).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.act, None, "Any act");
                for &a in &self.acts {
                    ui.selectable_value(&mut self.act, Some(a), act_label(a));
                }
            });
            ui.checkbox(&mut self.every_row, "Each place").on_hover_text("Every row the story places someone with, rather than one per person and model");
            ui.checkbox(&mut self.show_undrawn, "No model").on_hover_text("NPCs whose object names no model this view can find");
            ui.checkbox(&mut self.show_placeholders, "Inscriptions & test").on_hover_text("Unnamed rows, journals and inscriptions, and ids the game keeps for tests");
        });
        self.refilter();
        let Some(catalog) = self.ready().cloned() else { return };
        if !catalog.details_read && catalog.details_problem.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(crate::ui::components::hint(ui, "Finding each NPC's model"));
            });
        }
        ui.label(crate::ui::components::hint(ui, &format!("{} of {}", crate::ui::components::thousands(self.shown.len()), crate::ui::components::thousands(catalog.npcs.len()))));
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_HEIGHT, self.shown.len(), |ui, range| {
            for &at in &self.shown[range] {
                let n = &catalog.npcs[at];
                let short = n.id.strip_prefix("Metadata/").unwrap_or(&n.id);
                let under = if n.act == 0 { short.to_string() } else { format!("{} · {}", act_label(n.act), short) };
                if row(ui, n.label(), &under, self.npc == Some(at)).on_hover_text(&n.id).clicked() {
                    self.npc = Some(at);
                }
            }
        });
    }

    /// The picked one's numbers, in a right panel.
    pub fn details(&self, ui: &mut egui::Ui) -> CharacterActions {
        let mut actions = CharacterActions::default();
        let Some(picked) = self.picked() else { return actions };
        egui::Panel::right("character_details").resizable(true).default_size(320.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(4.0);
                match picked {
                    Picked::Player(p) => player_details(ui, p, &mut actions),
                    Picked::Npc(n) => {
                        let catalog = self.ready();
                        let (busy, problem) = catalog.map_or((false, None), |c| (!c.details_read && c.details_problem.is_none(), c.details_problem.as_deref()));
                        npc_details(ui, n, busy, problem, &mut actions)
                    }
                }
            });
        });
        actions
    }
}

/// A list row: the title over a weaker line.
fn row(ui: &mut egui::Ui, title: &str, under: &str, picked: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click());
    let visuals = ui.style().interact_selectable(&response, picked);
    if picked || response.hovered() {
        ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
    }
    let left = rect.left() + 8.0;
    ui.painter().text(egui::pos2(left, rect.top() + 4.0), egui::Align2::LEFT_TOP, title, egui::FontId::proportional(13.0), ui.visuals().text_color());
    ui.painter().text(egui::pos2(left, rect.top() + 19.0), egui::Align2::LEFT_TOP, under, egui::FontId::proportional(10.5), ui.visuals().weak_text_color());
    response
}

/// Text the tables mark as kept but not used (`[DNT-UNUSED] ...`).
fn unused(text: &str) -> bool {
    text.trim_start().starts_with("[DNT")
}

/// The text without its leading `[DNT...]` marker.
fn without_marker(text: &str) -> &str {
    match text.trim_start().strip_prefix("[DNT").and_then(|t| t.split_once(']')) {
        Some((_, rest)) => rest.trim_start(),
        None => text,
    }
}

/// The attributes a class leans on, from its starting numbers: those above the lowest.
fn attribute_label(p: &Player) -> String {
    let lowest = p.strength.min(p.dexterity).min(p.intelligence);
    let named: Vec<&str> = [("Str", p.strength), ("Dex", p.dexterity), ("Int", p.intelligence)].into_iter().filter(|(_, v)| *v > lowest).map(|(n, _)| n).collect();
    if named.is_empty() { "Str Dex Int".to_string() } else { named.join(" ") }
}

fn files(ui: &mut egui::Ui, list: impl IntoIterator<Item = (&'static str, String)>, actions: &mut CharacterActions) {
    for (role, file) in list {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(role).weak());
            if ui.link(short_path(&file)).on_hover_text(&file).clicked() {
                actions.open = Some(file.clone());
            }
        });
    }
}

fn player_details(ui: &mut egui::Ui, p: &Player, actions: &mut CharacterActions) {
    ui.heading(&p.name);
    ui.horizontal_wrapped(|ui| {
        tag(ui, &attribute_label(p));
        if !p.gender.is_empty() {
            tag(ui, if p.gender == "F" { "Female" } else if p.gender == "M" { "Male" } else { &p.gender });
        }
    });
    ui.label(RichText::new(&p.id).small().weak());
    if ui.small_button("Show row in Characters").clicked() {
        actions.open_row = Some(("Characters", p.row));
    }
    if !p.description.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new(&p.description).italics());
    }
    ui.add_space(6.0);
    section(ui, "Base", |ui| {
        grid(ui, "player_base", |ui| {
            pair(ui, "Life", p.life.to_string());
            pair(ui, "Mana", p.mana.to_string());
            pair(ui, "Strength", p.strength.to_string());
            pair(ui, "Dexterity", p.dexterity.to_string());
            pair(ui, "Intelligence", p.intelligence.to_string());
            pair(ui, "Unarmed attack time", format!("{:.2} s", p.weapon_speed as f64 / 1000.0));
            pair(ui, "Unarmed damage", format!("{} – {}", p.damage.0, p.damage.1));
            pair(ui, "Unarmed reach", p.attack_distance.to_string());
            pair(ui, "Size", p.size.to_string());
        });
        ui.label(crate::ui::components::hint(ui, "A level 1 character before its passives, gear and the game's per-level gains."));
    });
    if !p.traits.is_empty() && !unused(&p.traits) {
        section(ui, "Traits", |ui| {
            ui.label(&p.traits);
        });
    }
    section(ui, "Starts with", |ui| {
        for (row, name, id) in &p.start_weapons {
            if ui.link(if name.is_empty() { id.as_str() } else { name.as_str() }).on_hover_text(format!("{}\nShow its row in BaseItemTypes", id)).clicked() {
                actions.open_row = Some(("BaseItemTypes", *row));
            }
        }
        if !p.start_gem.is_empty() {
            ui.label(format!("Skill gem: {}", p.start_gem));
        }
        if p.start_weapons.is_empty() && p.start_gem.is_empty() {
            ui.label(RichText::new("Nothing").weak());
        }
        for (role, socket, file) in &p.items {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("held in the {} ({})", role, socket)).weak());
                if ui.link(short_path(file)).on_hover_text(file).clicked() {
                    actions.open = Some(file.clone());
                }
            });
        }
    });
    section(ui, &format!("Ascendancies ({})", p.ascendancies.len()), |ui| {
        if p.ascendancies.is_empty() {
            ui.label(RichText::new("None").weak());
        }
        for (at, a) in p.ascendancies.iter().enumerate() {
            if at > 0 {
                ui.separator();
            }
            ui.horizontal_wrapped(|ui| {
                if ui.link(RichText::new(without_marker(&a.name)).strong()).on_hover_text(format!("{}\nShow its row in Ascendancy", a.id)).clicked() {
                    actions.open_row = Some(("Ascendancy", a.row));
                }
                if a.disabled || unused(&a.name) {
                    ui.label(RichText::new("not offered").weak().small());
                }
            });
            if !a.flavour.is_empty() {
                ui.label(RichText::new(&a.flavour).italics().weak());
            }
        }
    });
    section(ui, "Files", |ui| {
        files(ui, std::iter::once(("object", p.object.clone())).chain(p.acts.iter().map(|a| ("actions", a.clone()))), actions);
    });
}

fn npc_details(ui: &mut egui::Ui, n: &Npc, busy: bool, problem: Option<&str>, actions: &mut CharacterActions) {
    ui.heading(n.label());
    ui.horizontal_wrapped(|ui| {
        tag(ui, &act_label(n.act));
        if !n.kind.is_empty() {
            tag(ui, &n.kind);
        }
        if !n.shop.is_empty() {
            tag(ui, "Vendor");
        }
        if !n.master.is_empty() {
            tag(ui, "Master");
        }
    });
    ui.label(RichText::new(&n.id).small().weak());
    if ui.small_button("Show row in NPCs").clicked() {
        actions.open_row = Some(("NPCs", n.row));
    }
    ui.add_space(6.0);
    section(ui, "About", |ui| {
        grid(ui, "npc_about", |ui| {
            if !n.short_name.is_empty() {
                pair(ui, "Short name", n.short_name.clone());
            }
            if !n.gender.is_empty() {
                pair(ui, "Gender", n.gender.clone());
            }
            if !n.shop.is_empty() {
                pair(ui, "Shop", n.shop.clone());
            }
            if !n.master.is_empty() {
                pair(ui, "Master", n.master.clone());
            }
            if !n.dialogue_style.is_empty() {
                pair(ui, "Dialogue style", n.dialogue_style.clone());
            }
            pair(ui, "Voice sets", n.audio.to_string());
            if !busy {
                pair(ui, "Talk options", n.talk.to_string());
            }
        });
        if !n.portrait.is_empty() {
            ui.label(RichText::new(format!("Portrait {}", n.portrait)).small().weak());
        }
    });
    if busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new("Finding its model and lines").weak());
        });
    } else if let Some(problem) = problem {
        ui.label(RichText::new(problem).color(egui::Color32::from_rgb(220, 120, 110)));
    } else {
        section(ui, "Model", |ui| {
            match &n.object {
                Some(object) => files(ui, [("object", object.clone())], actions),
                None => {
                    ui.label(RichText::new("Its object names no model").weak());
                }
            }
            if let Some(other) = &n.borrowed_from {
                ui.label(RichText::new(format!("Its own object names none; shown as {} of the same name", short_path(other))).small().weak());
            }
            files(ui, n.object_chain.iter().map(|f| ("type", f.clone())), actions);
        });
        section(ui, &format!("Lines ({})", n.lines.len()), |ui| {
            if n.lines.is_empty() {
                ui.label(RichText::new("None").weak());
            }
            let line = |ui: &mut egui::Ui, l: &crate::characters::Line, actions: &mut CharacterActions| {
                let text = l.text.replace("<continue>", "\n");
                if ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_text(format!("{}\nShow its row in NPCTextAudio", l.id)).clicked() {
                    actions.open_row = Some(("NPCTextAudio", l.row));
                }
                ui.add_space(4.0);
            };
            for l in n.lines.iter().take(LINES_SHOWN) {
                line(ui, l, actions);
            }
            if n.lines.len() > LINES_SHOWN {
                egui::CollapsingHeader::new(RichText::new(format!("{} more", n.lines.len() - LINES_SHOWN)).weak()).id_salt(("npc_lines", n.row)).show(ui, |ui| {
                    for l in &n.lines[LINES_SHOWN..] {
                        line(ui, l, actions);
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn npc(row: usize, id: &str, name: &str, act: i64, object: Option<&str>) -> Npc {
        Npc { row, id: id.into(), name: name.into(), act, object: object.map(str::to_string), ..Default::default() }
    }

    fn page(npcs: Vec<Npc>, details_read: bool) -> CharacterPage {
        let players = vec![Player { name: "Warrior".into(), id: "Metadata/Characters/Str/StrFourb".into(), object: "Metadata/Characters/Str/StrFourB.ao".into(), life: 15, strength: 15, dexterity: 7, intelligence: 7, ..Default::default() }];
        let mut p = CharacterPage::default();
        p.catalog = Some(Ok(Arc::new(Catalog { players, npcs, details_read, details_problem: None })));
        p.player = Some(0);
        p
    }

    /// Rows the story places one person with fold into one per person and model, and those without a model are
    /// left out once the models are known.
    #[test]
    fn npcs_fold_into_one_per_person_and_model() {
        let mut p = page(
            vec![
                npc(0, "Metadata/NPC/A/RenlyIntro", "Renly", 1, Some("renly.ao")),
                npc(1, "Metadata/NPC/A/RenlyLater", "Renly", 1, Some("renly.ao")),
                npc(2, "Metadata/NPC/A/Una", "Una", 1, Some("una.ao")),
                npc(3, "Metadata/NPC/Oba", "Oba", 0, None),
                npc(4, "Metadata/NPC/Info/Glyph", "Inscription", 2, None),
            ],
            true,
        );
        p.refilter();
        assert_eq!(p.shown, vec![0, 2]);
        p.every_row = true;
        p.refilter();
        assert_eq!(p.shown, vec![0, 1, 2]);
        p.show_undrawn = true;
        p.act = Some(0);
        p.refilter();
        assert_eq!(p.shown, vec![3]);
        p.act = None;
        p.show_placeholders = true;
        p.filter = "glyph".into();
        p.refilter();
        assert_eq!(p.shown, vec![4]);
    }

    /// A long weapon path wraps inside the details panel instead of pushing it wider and squeezing the model out.
    #[test]
    fn long_paths_keep_the_details_panel_its_width() {
        let mut p = page(Vec::new(), true);
        let catalog = Arc::get_mut(p.catalog.as_mut().unwrap().as_mut().unwrap()).unwrap();
        catalog.players[0].items = vec![("main hand", "R_Weapon".into(), format!("Metadata/Items/Weapons/{}/DullHatchetHeld.ao", "OneHandWeapons/OneHandAxes/AxesFour".repeat(4)))];
        catalog.players[0].ascendancies = vec![crate::characters::Ascendancy { name: "[DNT-UNUSED] Rodman".into(), ..Default::default() }];
        let ctx = egui::Context::default();
        let input = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))), ..Default::default() };
        let mut left = Vec::new();
        for _ in 0..5 {
            crate::ui::run_ui(&ctx, input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    p.list(ui);
                    p.details(ui);
                    left.push(ui.available_rect_before_wrap().width());
                });
            });
        }
        assert!(left.windows(2).all(|w| (w[0] - w[1]).abs() < 1.0), "the space for the model changed: {:?}", left);
        assert!(left[0] > 900.0, "{:?}", left);
        assert_eq!(without_marker("[DNT-UNUSED] Rodman"), "Rodman");
        assert!(unused("[DNT-UNUSED] Rodman") && !unused("Titan"));
    }

    #[test]
    fn the_page_draws_both_tabs() {
        let mut n = npc(0, "Metadata/NPC/A/Renly", "Renly", 1, Some("Metadata/NPC/A/renly.ao"));
        n.lines = vec![crate::characters::Line { row: 3, id: "RenlyHello".into(), text: "Well met.<continue>Again.".into() }];
        n.shop = "RenlyShop".into();
        let p = std::cell::RefCell::new(page(vec![n], true));
        let text = crate::ui::patch_page::painted_text(|ui| {
            let mut p = p.borrow_mut();
            p.list(ui);
            p.details(ui);
        });
        for wanted in ["Players", "NPCs", "Warrior", "Str", "Life", "Starts with"] {
            assert!(text.contains(wanted), "{} missing from\n{}", wanted, text);
        }
        p.borrow_mut().tab = Tab::Npcs;
        p.borrow_mut().npc = Some(0);
        let text = crate::ui::patch_page::painted_text(|ui| {
            let mut p = p.borrow_mut();
            p.list(ui);
            p.details(ui);
        });
        for wanted in ["Renly", "Act 1", "Vendor", "NPC/A/renly.ao", "Lines (1)", "Well met.", "1 of 1"] {
            assert!(text.contains(wanted), "{} missing from\n{}", wanted, text);
        }
        assert_eq!(p.borrow().picked().and_then(|p| p.object().map(str::to_string)).as_deref(), Some("Metadata/NPC/A/renly.ao"));
    }
}
