//! What a stance holds: the action files name a stance by the item stances it is held in, main hand first,
//! as `OneHandSwordShield` or `DaggerSceptre`, with `Town` or `Mounted` after it for where it is played.

use crate::catalog::{Class, Item, Stance};

/// Words a stance's name may end in that say where it is played, not what it holds.
const PLACES: [&str; 2] = ["Town", "Mounted"];

/// One hand of a stance: the role and socket the held item takes, and the item stance it is held in.
#[derive(Debug, Clone, PartialEq)]
pub struct Hand {
    pub role: &'static str,
    pub socket: &'static str,
    pub stance: String,
}

/// The item stances a stance's name is made of, in order; empty when it is not made of them alone, as `Unarmed` is not.
fn parts<'s>(name: &str, stances: &'s [Stance]) -> Vec<&'s Stance> {
    let mut name = name;
    while let Some(rest) = PLACES.iter().find_map(|p| name.strip_suffix(p)) {
        name = rest;
    }
    let mut out = Vec::new();
    while !name.is_empty() {
        let Some(stance) = stances.iter().filter(|s| !s.id.is_empty() && name.starts_with(s.id.as_str())).max_by_key(|s| s.id.len()) else { return Vec::new() };
        out.push(stance);
        name = &name[stance.id.len()..];
    }
    out
}

/// Where an item held in item stance `stance` goes, else `otherwise`, its hand's own socket. A bow is held in the left hand
/// and a quiver worn on the back, as the game's own archers carry them: the summoned skeleton archers hang their bows at
/// `L_Weapon` and their quivers at `aux_back_attachment` (Metadata/Monsters/Skeletons/PlayerSummoned/.../Archer).
fn socket(stance: &str, otherwise: &'static str) -> &'static str {
    match stance {
        "Bow" => "L_Weapon",
        "Quiver" => "Back",
        _ => otherwise,
    }
}

/// The hands of the innermost stance of `path` that is made of item stances, a block under `Unarmed` holding only in the off hand.
pub fn hands(path: &[String], stances: &[Stance]) -> Vec<Hand> {
    let Some(parts) = path.iter().rev().map(|n| parts(n, stances)).find(|p| !p.is_empty()) else { return Vec::new() };
    let mut out: Vec<Hand> = Vec::new();
    for part in parts {
        let main_free = !out.iter().any(|h| h.role == "main hand");
        let hand = if main_free && !part.off_hand {
            Hand { role: "main hand", socket: socket(&part.id, "R_Weapon"), stance: part.id.clone() }
        } else if !out.iter().any(|h| h.role == "off hand") {
            Hand { role: "off hand", socket: socket(&part.id, "L_Weapon"), stance: part.id.clone() }
        } else {
            continue;
        };
        out.push(hand);
    }
    out
}

/// The items held in item stance `stance`, the lowest to drop first.
pub fn choices<'i>(items: &'i [Item], stance: &str) -> Vec<&'i Item> {
    let mut out: Vec<&Item> = items.iter().filter(|i| i.stance == stance).collect();
    // Items that never drop, such as test and quest ones, go last, and those a skill makes, whose object is an effect's and not an item's, after the items.
    out.sort_by_key(|i| (i.drop_level <= 0, !i.object.to_ascii_lowercase().starts_with("metadata/items/"), i.drop_level, i.name.to_ascii_lowercase()));
    out
}

/// The item a class holds in item stance `stance`: one it starts with, else the first of `choices`.
pub fn pick<'i>(items: &'i [Item], stance: &str, class: &Class) -> Option<&'i Item> {
    let choices = choices(items, stance);
    choices.iter().find(|i| class.start_weapons.iter().any(|s| s.eq_ignore_ascii_case(&i.id))).or_else(|| choices.first()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stances() -> Vec<Stance> {
        [("Dagger", false), ("Wand", false), ("OneHandSword", false), ("Bow", false), ("Quiver", false), ("Shield", true), ("Sceptre", false), ("ThrownOneHandAxe", false), ("ThrownShield", true), ("Staff", false)]
            .into_iter()
            .map(|(id, off_hand)| Stance { id: id.to_string(), off_hand })
            .collect()
    }

    fn path(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn a_stance_holds_the_item_stances_its_name_is_made_of() {
        let s = stances();
        let held = |p: &[&str]| hands(&path(p), &s).into_iter().map(|h| (h.role, h.stance)).collect::<Vec<_>>();
        assert_eq!(held(&["OneHandSword", "OneHandSwordShield"]), vec![("main hand", "OneHandSword".to_string()), ("off hand", "Shield".to_string())]);
        assert_eq!(held(&["Dagger", "DaggerSceptre"]), vec![("main hand", "Dagger".to_string()), ("off hand", "Sceptre".to_string())]);
        assert_eq!(held(&["Bow", "BowQuiverMounted"]), vec![("main hand", "Bow".to_string()), ("off hand", "Quiver".to_string())]);
        assert_eq!(held(&["ThrownOneHandAxeThrownOneHandAxe"]), vec![("main hand", "ThrownOneHandAxe".to_string()), ("off hand", "ThrownOneHandAxe".to_string())]);
        assert_eq!(held(&["Staff", "StaffTown"]), vec![("main hand", "Staff".to_string())]);
    }

    #[test]
    fn a_bow_is_held_in_the_left_hand_and_its_quiver_worn_on_the_back() {
        let sockets: Vec<(&str, &str)> = hands(&path(&["Bow", "BowQuiver"]), &stances()).iter().map(|h| (h.role, h.socket)).collect();
        assert_eq!(sockets, vec![("main hand", "L_Weapon"), ("off hand", "Back")]);
        assert_eq!(hands(&path(&["OneHandSword"]), &stances())[0].socket, "R_Weapon");
    }

    #[test]
    fn a_shield_under_unarmed_is_held_in_the_off_hand_and_unarmed_holds_nothing() {
        let s = stances();
        assert_eq!(hands(&path(&["Unarmed", "Shield"]), &s), vec![Hand { role: "off hand", socket: "L_Weapon", stance: "Shield".to_string() }]);
        assert!(hands(&path(&["Unarmed"]), &s).is_empty());
        assert!(hands(&[], &s).is_empty());
        // A stance not made of item stances alone holds what the stance around it does.
        assert_eq!(hands(&path(&["Staff", "Facebreaker"]), &s).len(), 1);
    }

    #[test]
    fn the_class_holds_what_it_starts_with_else_the_lowest_to_drop() {
        let item = |id: &str, level: i64| Item { id: id.to_string(), name: id.to_string(), stance: "Staff".to_string(), object: format!("Metadata/Items/{}.ao", id), drop_level: level };
        let mut knife = item("Ethereal", 1);
        knife.object = "Metadata/Effects/Spells/bladeburst/animated_knife.ao".into();
        let items = vec![item("Dev", 0), knife, item("Ashen", 2), item("Gnarled", 12)];
        let mut class = Class { id: "c".into(), name: "c".into(), object: "c.ao".into(), actions: "c.act".into(), start_weapons: Vec::new() };
        assert_eq!(pick(&items, "Staff", &class).map(|i| i.id.as_str()), Some("Ashen"));
        class.start_weapons.push("gnarled".into());
        assert_eq!(pick(&items, "Staff", &class).map(|i| i.id.as_str()), Some("Gnarled"));
        assert_eq!(choices(&items, "Staff").last().map(|i| i.id.as_str()), Some("Dev"));
        assert!(pick(&items, "Bow", &class).is_none());
    }
}
