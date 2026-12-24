//! The Monsters page: every monster variety in a list to pick from, with its
//! model and base numbers beside it.

use crate::monsters::{Catalog, Variety};
use eframe::egui::{self, RichText};
use std::sync::Arc;

const ROW_HEIGHT: f32 = 34.0;

/// What a click on the page asks for.
#[derive(Default)]
pub struct MonsterActions {
    /// A game file to open.
    pub open: Option<String>,
    /// A table row to show: the table's name and the row.
    pub open_row: Option<(&'static str, usize)>,
    /// Actions for the model to play, the first it can: a skill's own, then those it falls back on.
    pub play: Option<Vec<String>>,
}

#[derive(Default)]
pub struct MonsterPage {
    catalog: Option<Result<Arc<Catalog>, String>>,
    loading: Option<std::sync::mpsc::Receiver<Result<Catalog, String>>>,
    /// The index (by address) and game the catalog was read for.
    read_for: Option<(usize, bool)>,
    filter: String,
    category: Option<String>,
    bosses_only: bool,
    show_placeholders: bool,
    /// Rows of the catalog the filters keep, worked out when they change.
    shown: Vec<usize>,
    shown_for: Option<(String, Option<String>, bool, bool)>,
    categories: Vec<String>,
    /// The picked variety, by catalog position.
    pub selected: Option<usize>,
    /// What came of the last action asked to play.
    pub played: Option<String>,
}

impl MonsterPage {
    /// Whether the catalog must be read again for this index and game; drops the old one when so.
    pub fn needs_reading(&mut self, key: (usize, bool)) -> bool {
        if self.read_for == Some(key) {
            return false;
        }
        *self = Self { filter: std::mem::take(&mut self.filter), ..Self::default() };
        self.read_for = Some(key);
        true
    }

    pub fn start(&mut self, rx: std::sync::mpsc::Receiver<Result<Catalog, String>>) {
        self.loading = Some(rx);
    }

    /// Takes the catalog when the worker sends it: the list, then again with the details.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.loading else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        match rx.try_recv() {
            Ok(read) => {
                let read = read.map(Arc::new);
                if let Ok(catalog) = &read {
                    let mut categories: Vec<String> = catalog.varieties.iter().map(|v| v.category.clone()).filter(|c| !c.is_empty()).collect();
                    categories.sort();
                    categories.dedup();
                    self.categories = categories;
                }
                self.catalog = Some(read);
                self.shown_for = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.loading = None;
                self.catalog = match self.catalog.take() {
                    None => Some(Err("Reading the monster tables stopped with an error.".to_string())),
                    Some(Ok(catalog)) if !catalog.details_read && catalog.details_problem.is_none() => {
                        let mut catalog = (*catalog).clone();
                        catalog.details_problem = Some("Reading the mods, skills and spawns stopped with an error.".to_string());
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

    /// Whether the details are still being read, and why they could not be.
    fn details_state(&self) -> (bool, Option<&str>) {
        match &self.catalog {
            Some(Ok(c)) => (!c.details_read && c.details_problem.is_none(), c.details_problem.as_deref()),
            _ => (false, None),
        }
    }

    pub fn picked(&self) -> Option<&Variety> {
        let catalog = self.catalog.as_ref()?.as_ref().ok()?;
        catalog.varieties.get(self.selected?)
    }

    /// The place whose `.env` lights the picked variety, and whether it is found there rather than lit as most are.
    pub fn picked_light(&self) -> Option<(&crate::monsters::Spawn, bool)> {
        let catalog = self.catalog.as_ref()?.as_ref().ok()?;
        catalog.light_for(catalog.varieties.get(self.selected?)?)
    }

    fn refilter(&mut self) {
        let key = (self.filter.to_lowercase(), self.category.clone(), self.bosses_only, self.show_placeholders);
        if self.shown_for.as_ref() == Some(&key) {
            return;
        }
        let Some(Ok(catalog)) = &self.catalog else { return };
        let words: Vec<&str> = key.0.split_whitespace().collect();
        self.shown = catalog
            .varieties
            .iter()
            .enumerate()
            .filter(|(_, v)| self.show_placeholders || !v.is_placeholder())
            .filter(|(_, v)| !self.bosses_only || v.boss)
            .filter(|(_, v)| self.category.as_ref().is_none_or(|c| *c == v.category))
            .filter(|(_, v)| {
                let (name, id) = (v.name.to_lowercase(), v.id.to_lowercase());
                words.iter().all(|w| name.contains(w) || id.contains(w))
            })
            .map(|(i, _)| i)
            .collect();
        self.shown.sort_by(|&a, &b| {
            let (a, b) = (&catalog.varieties[a], &catalog.varieties[b]);
            a.label().to_lowercase().cmp(&b.label().to_lowercase()).then_with(|| a.id.cmp(&b.id))
        });
        self.shown_for = Some(key);
    }

    /// The list with its filters, in a left panel.
    pub fn list(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("monster_list").resizable(true).default_size(300.0).show(ui, |ui| {
            ui.add_space(4.0);
            crate::ui::components::input::search_input(ui, &mut self.filter, "Name or id");
            ui.horizontal_wrapped(|ui| {
                let label = self.category.clone().unwrap_or_else(|| "Any category".to_string());
                egui::ComboBox::from_id_salt("monster_category").selected_text(label).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.category, None, "Any category");
                    for c in &self.categories {
                        ui.selectable_value(&mut self.category, Some(c.clone()), c);
                    }
                });
                ui.checkbox(&mut self.bosses_only, "Bosses");
                ui.checkbox(&mut self.show_placeholders, "Unnamed & test").on_hover_text("Varieties with no name, and ids the game keeps for tests and cosmetics");
            });
            self.refilter();
            let Some(Ok(catalog)) = &self.catalog else { return };
            ui.label(crate::ui::components::hint(ui, &format!("{} of {}", crate::ui::components::thousands(self.shown.len()), crate::ui::components::thousands(catalog.varieties.len()))));
            ui.separator();
            let catalog = catalog.clone();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_HEIGHT, self.shown.len(), |ui, range| {
                for &at in &self.shown[range] {
                    let v = &catalog.varieties[at];
                    let picked = self.selected == Some(at);
                    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click());
                    let visuals = ui.style().interact_selectable(&response, picked);
                    if picked || response.hovered() {
                        ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
                    }
                    let text = ui.visuals().text_color();
                    let weak = ui.visuals().weak_text_color();
                    let left = rect.left() + 8.0;
                    let mut title = v.label().to_string();
                    if v.boss {
                        title.push_str("  ★");
                    }
                    ui.painter().text(egui::pos2(left, rect.top() + 4.0), egui::Align2::LEFT_TOP, title, egui::FontId::proportional(13.0), text);
                    let short = v.id.strip_prefix("Metadata/Monsters/").unwrap_or(&v.id);
                    let under = if v.category.is_empty() { short.to_string() } else { format!("{} · {}", v.category, short) };
                    ui.painter().text(egui::pos2(left, rect.top() + 19.0), egui::Align2::LEFT_TOP, under, egui::FontId::proportional(10.5), weak);
                    if response.on_hover_text(&v.id).clicked() && self.selected != Some(at) {
                        self.selected = Some(at);
                        self.played = None;
                    }
                }
            });
        });
    }

    /// The picked variety's numbers, in a right panel.
    pub fn details(&self, ui: &mut egui::Ui) -> MonsterActions {
        let mut actions = MonsterActions::default();
        let Some(v) = self.picked() else { return actions };
        crate::ui::components::details_panel(ui, "monster_details", |ui| {
            ui.add_space(4.0);
            ui.heading(v.label());
            ui.horizontal_wrapped(|ui| {
                if !v.category.is_empty() {
                    tag(ui, &v.category);
                }
                if v.boss {
                    tag(ui, "Boss");
                }
            });
            ui.label(RichText::new(&v.id).small().weak());
            if ui.small_button("Show row in MonsterVarieties").clicked() {
                actions.open_row = Some(("MonsterVarieties", v.row));
            }
            ui.add_space(6.0);
            section(ui, "Base", |ui| {
                grid(ui, "monster_base", |ui| {
                    pair(ui, "Life", percent(v.life));
                    pair(ui, "Damage", percent(v.damage));
                    pair(ui, "Experience", percent(v.experience));
                    pair(ui, "Attack time", format!("{:.2} s", v.attack_time as f64 / 1000.0));
                    if let Some(crit) = v.attack_crit {
                        pair(ui, "Attack crit", format!("{:.2}%", crit));
                    }
                    pair(ui, "Attack range", format!("{} – {}", v.attack_distance.0, v.attack_distance.1));
                    pair(ui, "Aggro range", format!("{} – {}", v.aggro_range.0, v.aggro_range.1));
                    pair(ui, "Movement speed", v.movement_speed.to_string());
                    pair(ui, "Object size", v.object_size.to_string());
                    pair(ui, "Model size", percent(v.model_size));
                });
            });
            section(ui, "Defences", |ui| {
                grid(ui, "monster_defences", |ui| {
                    pair(ui, "Type", v.monster_type.clone());
                    pair(ui, "Armour", percent(v.armour));
                    pair(ui, "Evasion", percent(v.evasion));
                    pair(ui, "Energy shield", percent(v.energy_shield));
                    let r = &v.resistances;
                    for (name, tiers) in [("Fire", &r.fire), ("Cold", &r.cold), ("Lightning", &r.lightning), ("Chaos", &r.chaos)] {
                        let shown = if tiers.is_empty() { "—".to_string() } else { tiers.iter().map(|t| format!("{}%", t)).collect::<Vec<_>>().join(" / ") };
                        pair(ui, &format!("{} res", name), shown);
                    }
                });
                ui.label(crate::ui::components::hint(ui, "Armour, evasion and energy shield are hundredths of the base for the monster's level; resistances are by tier."));
            });
            match self.details_state() {
                (true, _) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Reading mods, skills and spawns").weak());
                    });
                }
                (false, Some(problem)) => {
                    ui.label(RichText::new(problem).color(egui::Color32::from_rgb(220, 120, 110)));
                }
                (false, None) => details_sections(ui, v, self.picked_light(), self.played.as_deref(), &mut actions),
            }
            if !v.items.is_empty() {
                section(ui, "Carries", |ui| {
                    for (role, socket, file) in &v.items {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{} ({})", role, socket)).weak());
                            if ui.link(short_path(file)).on_hover_text(file).clicked() {
                                actions.open = Some(file.clone());
                            }
                        });
                    }
                });
            }
            if !v.tags.is_empty() {
                section(ui, "Tags", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for name in &v.tags {
                            tag(ui, name);
                        }
                    });
                });
            }
            section(ui, "Files", |ui| {
                let ot = (!v.object_type.is_empty()).then(|| format!("{}.ot", v.object_type));
                let files = v.objects.iter().map(|f| ("object", f.clone()))
                    .chain(v.acts.iter().map(|f| ("actions", f.clone())))
                    .chain(ot.map(|f| ("type", f)))
                    .chain((!v.ai.is_empty()).then(|| ("AI", v.ai.clone())));
                for (role, file) in files {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(role).weak());
                        if ui.link(short_path(&file)).on_hover_text(&file).clicked() {
                            actions.open = Some(file.clone());
                        }
                    });
                }
            });
        });
        actions
    }
}

/// Skills, mods and where the variety is found.
fn details_sections(ui: &mut egui::Ui, v: &Variety, light: Option<(&crate::monsters::Spawn, bool)>, played: Option<&str>, actions: &mut MonsterActions) {
    section(ui, &format!("Skills ({})", v.skills.len()), |ui| {
        if v.skills.is_empty() {
            ui.label(RichText::new("None").weak());
        }
        if let Some(played) = played {
            ui.label(RichText::new(played).small().weak());
        }
        for (at, skill) in v.skills.iter().enumerate() {
            if at > 0 {
                ui.separator();
            }
            ui.horizontal_wrapped(|ui| {
                if !skill.animations.is_empty() && ui.small_button("▶").on_hover_text(format!("Play its action on the model: {}", skill.animations.join(", else "))).clicked() {
                    actions.play = Some(skill.animations.clone());
                }
                let title = if skill.name.is_empty() { skill.id.as_str() } else { skill.name.as_str() };
                if ui.link(RichText::new(title).strong()).on_hover_text(format!("{}\nShow its row in GrantedEffects", skill.id)).clicked() {
                    actions.open_row = Some(("GrantedEffects", skill.row));
                }
                let mut timing = format!("{:.2} s", skill.cast_time as f64 / 1000.0);
                if let Some(cooldown) = skill.cooldown {
                    timing.push_str(&format!(" · {:.1} s cooldown", cooldown as f64 / 1000.0));
                }
                ui.label(RichText::new(timing).weak().small());
            });
            if !skill.name.is_empty() {
                ui.label(RichText::new(&skill.id).weak().small());
            }
            if !skill.description.is_empty() {
                ui.label(RichText::new(&skill.description).italics());
            }
            text(ui, ui.scope_id().with(("skill", &skill.id, at)), &skill.text);
        }
    });
    section(ui, &format!("Mods ({})", v.mods.len()), |ui| {
        if v.mods.is_empty() {
            ui.label(RichText::new("None").weak());
        }
        let mut list = "";
        for (at, m) in v.mods.iter().enumerate() {
            if m.list != list {
                list = m.list;
                ui.label(RichText::new(list).small().weak());
            }
            ui.horizontal_wrapped(|ui| {
                if ui.link(&m.id).on_hover_text("Show its row in Mods").clicked() {
                    actions.open_row = Some(("Mods", m.row));
                }
                if !m.name.is_empty() {
                    ui.label(RichText::new(&m.name).weak());
                }
            });
            ui.indent(("monster_mod", at), |ui| text(ui, ui.scope_id().with(("mod", &m.id, at)), &m.text));
        }
    });
    section(ui, &format!("Found in ({})", v.spawns.len()), |ui| {
        if v.spawns.is_empty() {
            ui.label(RichText::new("No pack or area names it").weak());
        }
        match light {
            Some((spawn, true)) => ui.label(RichText::new(format!("The model is lit as in {} (Env above the model)", spawn.area)).small().weak()).on_hover_text(&spawn.environment),
            Some((spawn, false)) => ui.label(RichText::new(format!("The model is lit as in {}, where the most monsters are found (Env above the model)", spawn.area)).small().weak()).on_hover_text(&spawn.environment),
            None => ui.label(RichText::new("No area lights the model, so the preview's own lights stand in").small().weak()),
        };
        if v.spawns.is_empty() {
            return;
        }
        grid(ui, "monster_spawns", |ui| {
            for s in &v.spawns {
                ui.label(&s.area).on_hover_text(&s.area_id);
                let how = match &s.pack {
                    Some(pack) => format!("level {} · {} {}", s.level, s.how, pack),
                    None => format!("level {} · {}", s.level, s.how),
                };
                ui.label(RichText::new(how).weak().small());
                ui.end_row();
            }
        });
    });
}

/// Stat text, with the stats the game never shows folded away under it.
fn text(ui: &mut egui::Ui, id: egui::Id, text: &crate::monsters::Text) {
    for line in &text.lines {
        ui.label(line);
    }
    if !text.hidden.is_empty() {
        egui::CollapsingHeader::new(RichText::new(format!("{} hidden stats", text.hidden.len())).small().weak()).id_salt(id).show(ui, |ui| {
            for line in &text.hidden {
                ui.label(RichText::new(line).small().monospace().weak());
            }
        });
    }
}

/// A badge that wraps to the next line: sized before it is placed, as a framed label inside a wrapping row is not.
pub(crate) fn tag(ui: &mut egui::Ui, text: &str) {
    let visuals = &ui.visuals().widgets.noninteractive;
    let (fill, stroke, color) = (visuals.bg_fill, visuals.bg_stroke, ui.visuals().weak_text_color());
    let galley = egui::WidgetText::from(RichText::new(text).size(11.0).monospace()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Monospace);
    let margin = egui::vec2(8.0, 4.0);
    let (rect, _) = ui.allocate_exact_size(galley.size() + margin * 2.0, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(rect, 4.0, fill, stroke, egui::StrokeKind::Inside);
        ui.painter().galley(rect.min + margin, galley, color);
    }
}

pub(crate) fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).strong()).default_open(true).show(ui, add);
}

pub(crate) fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([12.0, 3.0]).striped(true).show(ui, add);
}

pub(crate) fn pair(ui: &mut egui::Ui, name: &str, value: String) {
    ui.label(RichText::new(name).weak());
    ui.label(value);
    ui.end_row();
}

fn percent(value: i64) -> String {
    format!("{}%", value)
}

pub(crate) fn short_path(path: &str) -> &str {
    path.strip_prefix("Metadata/").unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(entries: &[(&str, &str, &str, bool)]) -> Catalog {
        Catalog {
            varieties: entries
                .iter()
                .enumerate()
                .map(|(row, (id, name, category, boss))| Variety { row, id: id.to_string(), name: name.to_string(), category: category.to_string(), boss: *boss, ..Default::default() })
                .collect(),
            details_read: false,
            details_problem: None,
            common_light: None,
        }
    }

    fn page(c: Catalog) -> MonsterPage {
        let mut page = MonsterPage::default();
        page.catalog = Some(Ok(Arc::new(c)));
        page
    }

    #[test]
    fn filters_hide_placeholders_and_sort_by_name() {
        let mut p = page(catalog(&[
            ("Metadata/Monsters/B", "Zombie", "Undead", false),
            ("Metadata/Monsters/Test", "", "", false),
            ("Metadata/Monsters/A", "Archer", "Humanoid", true),
        ]));
        p.refilter();
        assert_eq!(p.shown, vec![2, 0]);
        p.show_placeholders = true;
        p.refilter();
        assert_eq!(p.shown.len(), 3);
    }

    #[test]
    fn filters_by_words_category_and_boss() {
        let mut p = page(catalog(&[
            ("Metadata/Monsters/Undead/Zombie", "Drowned Zombie", "Undead", false),
            ("Metadata/Monsters/Undead/Lich", "Lich", "Undead", true),
            ("Metadata/Monsters/Beast/Wolf", "Wolf", "Beast", false),
        ]));
        p.filter = "undead".to_string();
        p.refilter();
        assert_eq!(p.shown, vec![0, 1]);
        p.bosses_only = true;
        p.refilter();
        assert_eq!(p.shown, vec![1]);
        p.filter.clear();
        p.bosses_only = false;
        p.category = Some("Beast".to_string());
        p.refilter();
        assert_eq!(p.shown, vec![2]);
    }

    #[test]
    fn the_page_draws_the_list_and_the_picked_varietys_numbers() {
        let mut c = catalog(&[("Metadata/Monsters/Undead/Lich", "Lich", "Undead", true), ("Metadata/Monsters/Beast/Wolf", "Wolf", "Beast", false)]);
        let lich = &mut c.varieties[0];
        lich.life = 250;
        lich.resistances.fire = vec![30, 40];
        lich.objects = vec!["Metadata/Monsters/Undead/Lich.ao".to_string()];
        let p = std::cell::RefCell::new(page(c.clone()));
        p.borrow_mut().selected = Some(0);
        let text = crate::ui::patch_page::painted_text(|ui| {
            p.borrow_mut().details(ui);
        });
        assert!(text.contains("Reading mods, skills and spawns"), "{}", text);

        let lich = &mut c.varieties[0];
        lich.skills = vec![crate::monsters::Skill { id: "LichNova".into(), animations: vec!["SpellAreaOfEffect".into()], name: "Frost Nova".into(), cast_time: 800, cooldown: Some(4000), text: crate::monsters::Text { lines: vec!["Deals 10% less damage".into()], hidden: vec!["secret_stat 1".into()] }, ..Default::default() }];
        lich.mods = vec![crate::monsters::ModLine { list: "mods", id: "MonsterCannotBeStunned".into(), text: crate::monsters::Text { lines: vec!["Cannot be Stunned".into()], hidden: Vec::new() }, ..Default::default() }];
        lich.spawns = vec![crate::monsters::Spawn { area: "The Crypt (Act 1)".into(), area_id: "G1_10".into(), level: 12, how: "area boss", pack: None, environment: "Metadata/EnvironmentSettings/crypt.env".into() }];
        c.details_read = true;
        let p = std::cell::RefCell::new(page(c));
        p.borrow_mut().selected = Some(0);
        let text = crate::ui::patch_page::painted_text(|ui| {
            let mut p = p.borrow_mut();
            p.list(ui);
            p.details(ui);
        });
        for wanted in ["Wolf", "2 of 2", "250%", "30% / 40%", "Boss", "Monsters/Undead/Lich.ao", "Frost Nova", "4.0 s cooldown", "Deals 10% less damage", "1 hidden stats", "Cannot be Stunned", "The Crypt (Act 1)", "level 12 · area boss", "lit as in The Crypt (Act 1)", "▶"] {
            assert!(text.contains(wanted), "{} missing from\n{}", wanted, text);
        }
    }

    /// Tags wrap inside the details panel instead of pushing it wider each frame and squeezing the model out.
    #[test]
    fn many_tags_keep_the_details_panel_its_width() {
        let mut c = catalog(&[("Metadata/Monsters/Beast/Rhoa", "Rhoa", "Beast", false)]);
        c.varieties[0].tags = (0..40).map(|i| format!("monster_tag_{}", i)).collect();
        c.details_read = true;
        let mut p = page(c);
        p.selected = Some(0);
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
    }

    /// Content that cannot wrap scrolls sideways, so the panel stays the width it was given and can be dragged back.
    #[test]
    fn wide_content_keeps_the_details_panel_its_width() {
        use crate::monsters::{Skill, Spawn, Text};
        let long = "Expel your own blood as [Chain|Chaining] blood tendrils in a cone in front of you. ".repeat(3);
        let skill = Skill { id: "VaalBloodPriestExsanguinate".into(), name: "Exsanguinate".into(), description: long.clone(), text: Text { lines: vec![long.clone()], hidden: vec!["stat".into()] }, ..Default::default() };
        let spawn = Spawn { area: "An area with a rather long name (Act 1)".repeat(3), area_id: "G1".into(), level: 12, how: "pack", pack: Some("VaalMonstersLivingBloodPriestsPack".repeat(4)), environment: String::new() };
        type Change = Box<dyn Fn(&mut Variety)>;
        let cases: Vec<(&str, Change)> = vec![
            ("skills", Box::new(move |v| v.skills = vec![skill.clone(), skill.clone()])),
            ("spawns", Box::new(move |v| v.spawns = vec![spawn.clone()])),
            ("files", Box::new(|v| v.objects = vec![format!("Metadata/Monsters/{}.ao", "VaalMonsters/Living/BloodPriests/".repeat(6))])),
            ("items", Box::new(|v| v.items = vec![("main hand".into(), "R_Weapon".into(), format!("Art/{}.fmt", "BloodPriestMaleWeapon/".repeat(8)))])),
            ("type", Box::new(|v| v.monster_type = "VaalBloodPriest".repeat(12))),
        ];
        let mut wrong = Vec::new();
        for (name, change) in cases {
            let mut c = catalog(&[("Metadata/Monsters/Vaal/Priest", "Blood Priest", "Humanoid", false)]);
            change(&mut c.varieties[0]);
            c.details_read = true;
            let mut p = page(c);
            p.selected = Some(0);
            let ctx = egui::Context::default();
            let input = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))), ..Default::default() };
            let mut left = Vec::new();
            for _ in 0..8 {
                crate::ui::run_ui(&ctx, input(), |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        p.list(ui);
                        p.details(ui);
                        left.push(ui.available_rect_before_wrap().width());
                    });
                });
            }
            if left.iter().any(|w| *w < 900.0 || (w - left[0]).abs() > 1.0) {
                wrong.push(format!("{name}: {left:?}"));
            }
        }
        assert!(wrong.is_empty(), "the space for the model changed:\n{}", wrong.join("\n"));
    }

    #[test]
    fn the_details_panel_can_be_dragged_wider_and_back() {
        let mut c = catalog(&[("Metadata/Monsters/Vaal/Priest", "Blood Priest", "Humanoid", false)]);
        c.varieties[0].objects = vec![format!("Metadata/Monsters/{}.ao", "VaalMonsters/Living/BloodPriests/".repeat(6))];
        c.details_read = true;
        let mut p = page(c);
        p.selected = Some(0);
        let ctx = egui::Context::default();
        let mut frame = |events: Vec<egui::Event>| {
            let mut edge = 0.0;
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))), events, ..Default::default() };
            crate::ui::run_ui(&ctx, input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    p.list(ui);
                    p.details(ui);
                    edge = ui.available_rect_before_wrap().right();
                });
            });
            edge
        };
        let mut drag = |by: f32| {
            let from = frame(Vec::new());
            let button = |x: f32, pressed| egui::Event::PointerButton { pos: egui::pos2(x, 500.0), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(vec![egui::Event::PointerMoved(egui::pos2(from, 500.0))]);
            frame(vec![button(from, true)]);
            frame(vec![egui::Event::PointerMoved(egui::pos2(from + by, 500.0))]);
            frame(vec![button(from + by, false)]);
            (0..3).for_each(|_| drop(frame(Vec::new())));
            frame(Vec::new()) - from
        };
        for by in [-150.0, 150.0, 60.0] {
            let moved = drag(by);
            assert!((moved - by).abs() < 12.0, "dragged by {by}, moved {moved}");
        }
        assert!(drag(-1200.0) > -400.0, "the model keeps its room");
    }

    #[test]
    fn a_new_index_drops_the_old_catalog_but_keeps_the_filter() {
        let mut p = page(catalog(&[("Metadata/Monsters/A", "A", "", false)]));
        p.filter = "wolf".to_string();
        assert!(p.needs_reading((1, true)));
        assert!(p.catalog.is_none());
        assert_eq!(p.filter, "wolf");
        assert!(!p.needs_reading((1, true)));
    }
}
