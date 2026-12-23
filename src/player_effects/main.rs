//! Player effects: pick a class and one of its skills, and watch the class's body play the skill's action with the effects its timeline names.
//!
//! A second binary over the explorer's own modules, which it takes in whole so that their `crate::` paths hold.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code, unused_imports)]

#[path = "../adapters/mod.rs"]
pub mod adapters;
#[path = "../bundles/mod.rs"]
pub mod bundles;
#[path = "../calc/mod.rs"]
mod calc;
#[path = "../level_gen/mod.rs"]
pub mod level_gen;
#[path = "../shader/mod.rs"]
pub mod shader;
#[path = "../cli.rs"]
pub mod cli;
#[path = "../content_search.rs"]
pub mod content_search;
#[path = "../dat/mod.rs"]
mod dat;
#[path = "../data_export/mod.rs"]
pub mod data_export;
#[path = "../diff.rs"]
pub mod diff;
#[path = "../export.rs"]
pub mod export;
#[path = "../ggpk/mod.rs"]
mod ggpk;
#[path = "../locale_export.rs"]
mod locale_export;
#[path = "../monsters/mod.rs"]
pub mod monsters;
#[path = "../characters/mod.rs"]
pub mod characters;
#[path = "../ooz/mod.rs"]
mod ooz;
#[path = "../parsers/mod.rs"]
pub mod parsers;
#[path = "../patch_check.rs"]
pub mod patch_check;
#[path = "../patch_server.rs"]
pub mod patch_server;
#[path = "../pob_export/mod.rs"]
pub mod pob_export;
#[path = "../pob_tree/mod.rs"]
pub mod pob_tree;
#[path = "../render/mod.rs"]
mod render;
#[path = "../search.rs"]
pub mod search;
#[path = "../settings.rs"]
pub mod settings;
#[path = "../skill_tree/mod.rs"]
pub mod skill_tree;
#[path = "../skill_tree_export/mod.rs"]
pub mod skill_tree_export;
#[path = "../table_export.rs"]
pub mod table_export;
#[path = "../ui/mod.rs"]
mod ui;
#[path = "../update.rs"]
pub mod update;

mod actions;
mod app;
mod catalog;
mod marks;
mod projectile;
mod scene;
mod weapons;

fn main() -> eframe::Result<()> {
    app::run()
}
