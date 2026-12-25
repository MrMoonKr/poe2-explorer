use serde::{Deserialize, Serialize};

/// Filename for the cached, parsed `Bundles2/_.index.bin` with its streamed textures (bincode); the `.v3.` drops caches built without the unnamed ones.
pub const INDEX_CACHE_FILENAME: &str = "bundles2.v3.cache";
/// Index caches from before the streamed textures and the unnamed ones, newest first, removed once a snapshot no longer needs them.
const RETIRED_INDEX_CACHE_FILENAMES: [&str; 2] = ["bundles2.v2.cache", "bundles2.cache"];
/// Filename for the cached tree-view node list built from the index.
/// The `.v2.` marks the tree node schema version — bump it if `TreeView`'s
/// cached node layout changes so old caches are ignored rather than
/// deserialized into the wrong shape.
pub const TREE_CACHE_FILENAME: &str = "bundles2.tree.v2.cache";
/// Tree cache built with shader-cache entries filtered out (see `AppSettings::hide_shader_cache`).
pub const TREE_CACHE_NOSHADER_FILENAME: &str = "bundles2.tree.v2.noshader.cache";

/// Filename recording which patch the disk caches were built for.
pub const CACHE_STAMP_FILENAME: &str = "cache.patch";

/// Whether caches stamped `stamped` can be trusted to describe `version`.
/// Caches written before stamping existed carry no stamp at all, and then the
/// saved patch version is the only other record of what they were built
/// against, so they are kept only when it agrees.
fn cache_matches_patch(stamped: Option<&str>, version: &str, saved_version: &str) -> bool {
    match stamped {
        Some(stamp) => stamp == version,
        None => saved_version == version,
    }
}

/// Which game an install, its caches and its exports belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Game {
    #[default]
    Poe2,
    Poe1,
}

impl Game {
    pub fn from_is_poe2(is_poe2: bool) -> Self {
        if is_poe2 { Game::Poe2 } else { Game::Poe1 }
    }

    pub fn is_poe2(self) -> bool {
        self == Game::Poe2
    }

    pub fn label(self) -> &'static str {
        match self {
            Game::Poe2 => "PoE 2",
            Game::Poe1 => "PoE 1",
        }
    }
}

pub fn tree_cache_filename(hide_shader_cache: bool) -> &'static str {
    if hide_shader_cache { TREE_CACHE_NOSHADER_FILENAME } else { TREE_CACHE_FILENAME }
}


#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppSettings {
    pub ggpk_path: Option<String>,
    #[serde(default)]
    pub steam_path: Option<String>,
    pub recent_files: Vec<String>,
    #[serde(default = "default_patch_version")]
    pub poe2_patch_version: String,
    #[serde(default = "default_auto_detect_patch_version")]
    pub auto_detect_patch_version: bool,
    #[serde(default = "default_auto_update_schema")]
    pub auto_update_schema: bool,
    pub schema_local_path: Option<String>,
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Drop the ~2.8M `shadercache*/` blobs from the index at load time.
    #[serde(default = "default_hide_shader_cache")]
    pub hide_shader_cache: bool,
    /// The game the explorer opens; `ggpk_path`, `steam_path` and
    /// `poe2_patch_version` belong to PoE 2.
    #[serde(default)]
    pub game: Game,
    #[serde(default)]
    pub poe1_ggpk_path: Option<String>,
    #[serde(default)]
    pub poe1_steam_path: Option<String>,
    #[serde(default)]
    pub poe1_patch_version: String,
}

fn default_hide_shader_cache() -> bool {
    true
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_patch_version() -> String {
    "4.5.1.1.4".to_string()
}

fn default_auto_detect_patch_version() -> bool {
    true
}

fn default_auto_update_schema() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            ggpk_path: None,
            steam_path: None,
            recent_files: Vec::new(),
            poe2_patch_version: default_patch_version(),
            auto_detect_patch_version: default_auto_detect_patch_version(),
            auto_update_schema: default_auto_update_schema(),
            schema_local_path: None,
            theme: default_theme(),
            hide_shader_cache: default_hide_shader_cache(),
            game: Game::default(),
            poe1_ggpk_path: None,
            poe1_steam_path: None,
            poe1_patch_version: String::new(),
        }
    }
}

use std::path::PathBuf;

/// The file the settings are kept in: `config.ini` beside the program, so each copy of it keeps its own. Cargo puts the
/// tests, and the programs they run, in the `deps` folder below the programs, and those share the programs' file.
pub fn config_path() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    Some(beside_the_programs(&dir).join(CONFIG_FILENAME))
}

fn beside_the_programs(dir: &std::path::Path) -> &std::path::Path {
    match (dir.file_name(), dir.parent()) {
        (Some(name), Some(up)) if name == "deps" => up,
        _ => dir,
    }
}

pub const CONFIG_FILENAME: &str = "config.ini";
/// An INI section's `key = value` lines, in order.
pub type IniLines = Vec<(String, String)>;
/// The sections of `config.ini` the app's settings are kept in: the values, and the recent files one to a line.
const SETTINGS_SECTION: &str = "settings";
const RECENT_SECTION: &str = "recent_files";

/// The `[name]` section of the INI file at `path`, if the file has one.
pub fn read_config_section(path: &std::path::Path, name: &str) -> Option<Vec<(String, String)>> {
    ini_section(&std::fs::read_to_string(path).ok()?, name)
}

/// Writes each of `sections` into the INI file at `path`, leaving its other sections and lines as they were.
pub fn write_config_sections(path: &std::path::Path, sections: &[(&str, Vec<(String, String)>)]) {
    let mut text = std::fs::read_to_string(path).unwrap_or_default();
    for (name, lines) in sections {
        text = with_ini_section(&text, name, lines);
    }
    let _ = std::fs::write(path, text);
}

/// The `key = value` lines of an INI file's `[name]` section, if it has one. Comments (`;` or `#`) and blank lines are
/// passed over, and keys are taken in lower case.
pub(crate) fn ini_section(text: &str, name: &str) -> Option<Vec<(String, String)>> {
    let mut lines = None;
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if lines.is_some() {
                break;
            }
            if section.trim().eq_ignore_ascii_case(name) {
                lines = Some(Vec::new());
            }
            continue;
        }
        if let (Some(lines), Some((key, value))) = (lines.as_mut(), line.split_once('=')) {
            if !line.starts_with(';') && !line.starts_with('#') {
                lines.push((key.trim().to_ascii_lowercase(), value.trim().to_string()));
            }
        }
    }
    lines
}

/// `text` with its `[name]` section holding `lines`, in its place when it has one and at the end otherwise; every other
/// section, and every line outside them, as it was.
pub(crate) fn with_ini_section(text: &str, name: &str, lines: &[(String, String)]) -> String {
    let section: String = std::iter::once(format!("[{}]\n", name)).chain(lines.iter().map(|(k, v)| format!("{} = {}\n", k, v))).collect();
    let mut out = String::new();
    let (mut inside, mut written) = (false, false);
    for line in text.lines() {
        let header = line.trim().strip_prefix('[').and_then(|l| l.strip_suffix(']'));
        if let Some(header) = header {
            inside = header.trim().eq_ignore_ascii_case(name);
            if inside && !written {
                out.push_str(&section);
                written = true;
            }
            if inside {
                continue;
            }
        }
        if !inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !written {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&section);
    }
    out
}


/// How much each cache keeps of what has been read. The numbers are the `[cache]` section of `config.ini`, which holds
/// them from one run to the next and can be edited there or in the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheLimit {
    Chunks,
    Files,
    Materials,
    GpuMaterials,
    Parsed,
    Images,
    Models,
    Scenes,
    AreaLights,
}

/// What a limit is called in the file and on screen, and the numbers it takes.
pub struct CacheLimitInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    /// Counted in megabytes rather than in things.
    pub megabytes: bool,
    pub default: u32,
    pub range: std::ops::RangeInclusive<u32>,
}

const CACHE_SECTION: &str = "cache";

impl CacheLimit {
    pub const ALL: [Self; 9] = [Self::Chunks, Self::Files, Self::Materials, Self::GpuMaterials, Self::Parsed, Self::Images, Self::Models, Self::Scenes, Self::AreaLights];

    pub fn info(self) -> CacheLimitInfo {
        let info = |key, label, about, megabytes, default, range| CacheLimitInfo { key, label, about, megabytes, default, range };
        match self {
            Self::Chunks => info("bundle_chunks_mb", "Bundle chunks", "Decompressed parts of bundles, so files that lie together are read once.", true, 128, 16..=8192),
            Self::Files => info("file_bytes_mb", "File bytes", "The bytes of opened files.", true, 96, 16..=8192),
            Self::Materials => info("materials_mb", "3D textures in memory", "Decoded textures of the 3D views, one the materials share counted once. Those in view are always kept.", true, 512, 64..=32768),
            Self::GpuMaterials => info("gpu_materials_mb", "3D textures on the graphics card", "Those in view are always kept.", true, 512, 64..=32768),
            Self::Parsed => info("parsed_files", "Parsed files", "Models, graphs, tables of text and other files as their viewers read them.", false, 32, 1..=2000),
            Self::Images => info("image_textures", "Images", "Pictures opened in the image viewer.", false, 16, 1..=512),
            Self::Models => info("assembled_models", "Assembled models", "Monsters, characters and objects put together from their parts.", false, 6, 1..=64),
            Self::Scenes => info("scenes", "Hideouts and levels", "Whole places built in 3D, each of which can take gigabytes.", false, 2, 1..=16),
            Self::AreaLights => info("area_lights", "Area lights", "The environments models are lit by.", false, 6, 1..=64),
        }
    }

    /// The limits in use, first read from `config.ini`; tests keep to the defaults whatever that file says.
    fn all() -> &'static [std::sync::atomic::AtomicU32; Self::ALL.len()] {
        static LIMITS: std::sync::OnceLock<[std::sync::atomic::AtomicU32; CacheLimit::ALL.len()]> = std::sync::OnceLock::new();
        LIMITS.get_or_init(|| {
            let saved = if cfg!(test) { None } else { config_path().and_then(|path| read_config_section(&path, CACHE_SECTION)) };
            Self::from_ini(&saved.unwrap_or_default()).map(std::sync::atomic::AtomicU32::new)
        })
    }

    /// Each limit from INI lines: its default when it is missing or no number, and its nearest allowed number when out of range.
    fn from_ini(lines: &[(String, String)]) -> [u32; Self::ALL.len()] {
        Self::ALL.map(|limit| {
            let info = limit.info();
            let saved = lines.iter().find(|(key, _)| key == info.key).and_then(|(_, value)| value.parse::<u64>().ok());
            saved.map_or(info.default, |value| value.clamp(u64::from(*info.range.start()), u64::from(*info.range.end())) as u32)
        })
    }

    /// The limit in its own unit.
    pub fn get(self) -> u32 {
        Self::all()[self as usize].load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The limit as a count.
    pub fn count(self) -> usize {
        self.get() as usize
    }

    /// A limit in megabytes, in bytes.
    pub fn bytes(self) -> usize {
        self.count() << 20
    }

    /// Changes the limit for every cache from now on; `save` keeps it for the next run.
    pub fn set(self, value: u32) {
        let range = self.info().range;
        Self::all()[self as usize].store(value.clamp(*range.start(), *range.end()), std::sync::atomic::Ordering::Relaxed);
    }

    pub fn save() {
        if let Some(path) = config_path() {
            Self::save_to(&path);
        }
    }

    fn save_to(path: &std::path::Path) {
        let lines = Self::ALL.map(|limit| (limit.info().key.to_string(), limit.get().to_string())).to_vec();
        write_config_sections(path, &[(CACHE_SECTION, lines)]);
    }

    /// Writes the limits out when the file does not name them all, so they are there to be edited.
    pub fn save_missing() {
        let saved = config_path().and_then(|path| read_config_section(&path, CACHE_SECTION)).unwrap_or_default();
        if Self::ALL.iter().any(|limit| !saved.iter().any(|(key, _)| key == limit.info().key)) {
            Self::save();
        }
    }
}

impl AppSettings {
    pub fn patch_version(&self, game: Game) -> &str {
        match game {
            Game::Poe2 => &self.poe2_patch_version,
            Game::Poe1 => &self.poe1_patch_version,
        }
    }

    pub fn ggpk_path_for(&self, game: Game) -> Option<&String> {
        match game {
            Game::Poe2 => self.ggpk_path.as_ref(),
            Game::Poe1 => self.poe1_ggpk_path.as_ref(),
        }
    }

    pub fn steam_path_for(&self, game: Game) -> Option<&String> {
        match game {
            Game::Poe2 => self.steam_path.as_ref(),
            Game::Poe1 => self.poe1_steam_path.as_ref(),
        }
    }

    pub fn set_patch_version(&mut self, game: Game, version: String) {
        match game {
            Game::Poe2 => self.poe2_patch_version = version,
            Game::Poe1 => self.poe1_patch_version = version,
        }
    }

    /// Records where one game's install is, leaving the other game's alone.
    pub fn set_ggpk_path(&mut self, game: Game, path: Option<String>) {
        match game {
            Game::Poe2 => self.ggpk_path = path,
            Game::Poe1 => self.poe1_ggpk_path = path,
        }
    }

    pub fn set_steam_path(&mut self, game: Game, path: Option<String>) {
        match game {
            Game::Poe2 => self.steam_path = path,
            Game::Poe1 => self.poe1_steam_path = path,
        }
    }

    pub fn install_root(&self, game: Game) -> Option<&std::path::Path> {
        std::path::Path::new(self.ggpk_path_for(game).or(self.steam_path_for(game))?).parent()
    }

    /// The patch the saved install of `game` is on, by its client log.
    pub fn installed_patch(&self, game: Game) -> Option<String> {
        crate::data_export::detect_version(self.install_root(game)?)
    }

    /// The protocol number the saved install of `game` last sent its patch server.
    pub fn patch_protocol(&self, game: Game) -> Option<u8> {
        crate::patch_server::logged_protocol(self.install_root(game)?)
    }

    pub fn get_app_data_dir() -> PathBuf {

        if let Ok(app_data) = std::env::var("APPDATA") {
            let path = PathBuf::from(app_data).join("ggpk-explorer");
            if !path.exists() {
                let _ = std::fs::create_dir_all(&path);
            }
            return path;
        }
        

        PathBuf::from(".")
    }

    /// The settings in `config.ini` beside the program. Where it has none yet, those an earlier version kept in the app
    /// data folder's `settings.json` are taken, and written to `config.ini` from then on.
    pub fn load() -> Self {
        if let Some(settings) = config_path().and_then(|path| Self::load_from(&path)) {
            return settings;
        }
        let earlier = std::fs::read_to_string(Self::get_app_data_dir().join("settings.json")).ok().and_then(|text| serde_json::from_str::<Self>(&text).ok());
        match earlier {
            Some(settings) => {
                settings.save();
                settings
            }
            None => Self::default(),
        }
    }

    pub fn save(&self) {
        if let Some(path) = config_path() {
            self.save_to(&path);
        }
    }

    /// The settings in the INI file at `path`, if it has a settings section.
    pub fn load_from(path: &std::path::Path) -> Option<Self> {
        let values = read_config_section(path, SETTINGS_SECTION)?;
        let recent = read_config_section(path, RECENT_SECTION).unwrap_or_default();
        Some(Self::from_ini(&values, &recent))
    }

    pub fn save_to(&self, path: &std::path::Path) {
        let (values, recent) = self.to_ini();
        write_config_sections(path, &[(SETTINGS_SECTION, values), (RECENT_SECTION, recent)]);
    }

    /// The settings as INI lines: each value by its name (one not set left out), and the recent files numbered from 1.
    fn to_ini(&self) -> (IniLines, IniLines) {
        let mut values = Vec::new();
        let mut recent = Vec::new();
        if let Ok(serde_json::Value::Object(fields)) = serde_json::to_value(self) {
            for (key, value) in fields {
                match value {
                    serde_json::Value::Null => {}
                    serde_json::Value::String(text) => values.push((key, text)),
                    serde_json::Value::Array(items) if key == RECENT_SECTION => {
                        recent = items.iter().filter_map(|v| v.as_str()).enumerate().map(|(i, file)| ((i + 1).to_string(), file.to_string())).collect();
                    }
                    other => values.push((key, other.to_string())),
                }
            }
        }
        (values, recent)
    }

    /// The settings the INI lines give, read the way each value's default is typed; a value missing or unreadable keeps
    /// its default.
    fn from_ini(values: &[(String, String)], recent: &[(String, String)]) -> Self {
        let Ok(serde_json::Value::Object(mut fields)) = serde_json::to_value(Self::default()) else { return Self::default() };
        for (key, text) in values {
            let value = match fields.get(key) {
                Some(serde_json::Value::Bool(_)) => match text.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => Some(serde_json::Value::Bool(true)),
                    "false" | "0" | "no" | "off" => Some(serde_json::Value::Bool(false)),
                    _ => None,
                },
                Some(serde_json::Value::Number(_)) => serde_json::from_str::<serde_json::Number>(text).ok().map(serde_json::Value::Number),
                Some(serde_json::Value::String(_) | serde_json::Value::Null) => Some(serde_json::Value::String(text.clone())),
                _ => None,
            };
            if let Some(value) = value {
                fields.insert(key.clone(), value);
            }
        }
        let mut files: Vec<(u32, &str)> = recent.iter().filter_map(|(n, file)| Some((n.parse().ok()?, file.as_str()))).collect();
        files.sort_by_key(|(n, _)| *n);
        fields.insert(RECENT_SECTION.to_string(), files.into_iter().map(|(_, f)| serde_json::Value::String(f.to_string())).collect());
        let fallback = fields.clone();
        serde_json::from_value(serde_json::Value::Object(fields)).unwrap_or_else(|_| {
            // A value the settings cannot take (a game by an unknown name, say) is dropped for its default, not the file.
            let defaults = serde_json::to_value(Self::default()).unwrap_or_default();
            let mut kept = serde_json::Map::new();
            for (key, value) in fallback {
                let mut one = defaults.clone();
                one[&key] = value.clone();
                let usable = serde_json::from_value::<Self>(one).is_ok();
                kept.insert(key.clone(), if usable { value } else { defaults[&key].clone() });
            }
            serde_json::from_value(serde_json::Value::Object(kept)).unwrap_or_default()
        })
    }

    /// One game's cache folder. PoE 2 keeps the app data folder its caches have
    /// always used; PoE 1 gets its own, so the two indexes and patch stamps do
    /// not overwrite each other.
    pub fn cache_dir(game: Game) -> PathBuf {
        let dir = Self::get_app_data_dir();
        match game {
            Game::Poe2 => dir,
            Game::Poe1 => {
                let dir = dir.join("poe1");
                let _ = std::fs::create_dir_all(&dir);
                dir
            }
        }
    }

    pub fn index_cache_path(game: Game) -> PathBuf {
        Self::cache_dir(game).join(INDEX_CACHE_FILENAME)
    }

    pub fn tree_cache_path(game: Game, hide_shader_cache: bool) -> PathBuf {
        Self::cache_dir(game).join(tree_cache_filename(hide_shader_cache))
    }

    /// Downloaded CDN bundles and other per-file caches.
    pub fn file_cache_dir(game: Game) -> PathBuf {
        Self::cache_dir(game).join("cache")
    }

    pub fn get_cache_size(game: Game) -> u64 {
        let dir = Self::cache_dir(game);
        let cache_dir = dir.join("cache");
        let cache_file = dir.join(INDEX_CACHE_FILENAME);
        let tree_caches = [dir.join(TREE_CACHE_FILENAME), dir.join(TREE_CACHE_NOSHADER_FILENAME)];
        let mut size = 0;

        if cache_dir.exists() {
             for entry in walkdir::WalkDir::new(&cache_dir).into_iter().filter_map(|e| e.ok()) {
                 if let Ok(metadata) = entry.metadata() {
                     if metadata.is_file() {
                         size += metadata.len();
                     }
                 }
             }
        }

        if cache_file.exists() {
             if let Ok(metadata) = std::fs::metadata(&cache_file) {
                 size += metadata.len();
             }
        }

        for tree_cache in &tree_caches {
            if let Ok(metadata) = std::fs::metadata(tree_cache) {
                size += metadata.len();
            }
        }
        
        size
    }

    /// Records which patch the caches now hold, so a later run can tell whether
    /// they still describe the installed game.
    pub fn stamp_cache_patch(version: &str, game: Game) -> std::io::Result<()> {
        std::fs::write(Self::cache_dir(game).join(CACHE_STAMP_FILENAME), version)
    }

    /// Clears the disk caches unless they were already built for `version`, and
    /// re-stamps them either way. The index, tree and CDN caches key on file
    /// names alone, and a patch rewrites bundle contents under unchanged names,
    /// so carrying them across a patch reads back wrong data rather than merely
    /// stale data. Returns whether anything was cleared.
    /// Saves the outgoing patch's index before it is wiped. The index cache is
    /// the only full record of what the last patch shipped, so a diff against
    /// the next one is impossible once it is gone.
    fn snapshot_outgoing(old_version: &str, game: Game) {
        if old_version.is_empty() || crate::diff::has_snapshot_for_version(old_version, game) {
            return;
        }
        let cache = Self::index_cache_path(game);
        let older = || RETIRED_INDEX_CACHE_FILENAMES.iter().map(|name| Self::cache_dir(game).join(name)).find(|path| path.exists());
        let loaded = if cache.exists() {
            crate::bundles::index::Index::load_from_cache(&cache)
        } else if let Some(older) = older() {
            crate::bundles::index::Index::load_from_older_cache(older)
        } else {
            return;
        };
        match loaded {
            Ok(mut index) => {
                index.drop_shader_cache();
                match crate::diff::take_snapshot(&index, old_version, "auto (pre-patch index cache)", game) {
                    Ok(_) => println!("Saved a snapshot of patch {} before clearing the caches", old_version),
                    Err(e) => println!("Could not snapshot patch {}: {}", old_version, e),
                }
            }
            Err(e) => println!("Could not read the index cache to snapshot patch {}: {}", old_version, e),
        }
    }

    pub fn sync_cache_to_patch(version: &str, game: Game) -> std::io::Result<bool> {
        let stamped = std::fs::read_to_string(Self::cache_dir(game).join(CACHE_STAMP_FILENAME)).ok();
        let stamped = stamped.as_deref().map(str::trim);
        if stamped == Some(version) {
            Self::remove_retired_caches(game);
            return Ok(false);
        }
        let settings = Self::load();
        let saved_version = settings.patch_version(game).to_string();
        let adopt = cache_matches_patch(stamped, version, &saved_version);
        if !adopt {
            Self::snapshot_outgoing(stamped.unwrap_or(&saved_version), game);
            Self::clear_cache(game)?;
        }
        Self::remove_retired_caches(game);
        Self::stamp_cache_patch(version, game)?;
        Ok(!adopt)
    }

    fn remove_retired_caches(game: Game) {
        for retired in RETIRED_INDEX_CACHE_FILENAMES {
            let _ = std::fs::remove_file(Self::cache_dir(game).join(retired));
        }
    }

    pub fn clear_cache(game: Game) -> std::io::Result<()> {
        let dir = Self::cache_dir(game);
        let cache_dir = dir.join("cache");
        let cache_file = dir.join(INDEX_CACHE_FILENAME);
        let tree_caches = [dir.join(TREE_CACHE_FILENAME), dir.join(TREE_CACHE_NOSHADER_FILENAME)];

        if cache_dir.exists() {
            std::fs::remove_dir_all(&cache_dir)?;
            std::fs::create_dir_all(&cache_dir)?;
        }
        
        if cache_file.exists() {
            std::fs::remove_file(&cache_file)?;
        }

        for tree_cache in &tree_caches {
            if tree_cache.exists() {
                std::fs::remove_file(tree_cache)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod cache_stamp_tests {
    use super::cache_matches_patch;

    #[test]
    fn a_stamp_decides_on_its_own() {
        assert!(cache_matches_patch(Some("4.5.5.1"), "4.5.5.1", "anything"));
        assert!(!cache_matches_patch(Some("4.5.5.1"), "4.5.5.2", "4.5.5.2"));
    }

    /// Caches written before stamping existed fall back to the saved version.
    #[test]
    fn without_a_stamp_the_saved_version_decides() {
        assert!(cache_matches_patch(None, "4.5.5.1", "4.5.5.1"));
        assert!(!cache_matches_patch(None, "4.5.5.2", "4.5.5.1"));
    }
}

#[cfg(test)]
mod saved_settings_tests {
    use super::{AppSettings, Game};

    #[test]
    fn settings_saved_by_an_earlier_version_still_load() {
        let saved = r#"{
            "ggpk_path": "D:/PoE2/Content.ggpk",
            "steam_path": null,
            "recent_files": ["data/balance/mods.datc64"],
            "poe2_patch_version": "0.5.5.4",
            "auto_detect_patch_version": true,
            "auto_update_schema": false,
            "schema_local_path": null,
            "patch_version_source_url": "https://example.invalid",
            "theme": "dark",
            "hide_shader_cache": true,
            "game": "Poe1",
            "poe1_ggpk_path": "D:/PoE1/Content.ggpk",
            "poe1_steam_path": null,
            "poe1_patch_version": "3.29.3.3"
        }"#;
        let settings: AppSettings = serde_json::from_str(saved).expect("a field that was removed must not stop the file loading");
        assert_eq!(settings.game, Game::Poe1);
        assert_eq!(settings.ggpk_path_for(Game::Poe2).map(String::as_str), Some("D:/PoE2/Content.ggpk"));
        assert_eq!(settings.ggpk_path_for(Game::Poe1).map(String::as_str), Some("D:/PoE1/Content.ggpk"));
        assert_eq!((settings.patch_version(Game::Poe2), settings.patch_version(Game::Poe1)), ("0.5.5.4", "3.29.3.3"));
        assert!(!settings.auto_update_schema && settings.theme == "dark");
    }

    /// The settings go to `config.ini` and come back as they were, in a file the view's settings share.
    #[test]
    fn settings_outlast_the_app_in_config_ini() {
        let file = std::env::temp_dir().join(format!("ggpk_settings_{}.ini", std::process::id()));
        std::fs::write(&file, "[view]\nbloom = false\n").unwrap();
        let mut settings = AppSettings { ggpk_path: Some("D:/PoE2/Content.ggpk".into()), game: Game::Poe1, auto_update_schema: false, theme: "dark".into(), ..AppSettings::default() };
        settings.recent_files = vec!["data/balance/mods.datc64".into(), "art/a b.dds".into()];
        settings.save_to(&file);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("[view]\nbloom = false\n"), "the view's section stays: {}", text);
        assert!(text.contains("ggpk_path = D:/PoE2/Content.ggpk\n") && text.contains("game = Poe1\n") && text.contains("[recent_files]\n1 = data/balance/mods.datc64\n2 = art/a b.dds\n"), "{}", text);
        assert!(!text.contains("steam_path"), "a value not set is left out: {}", text);
        let back = AppSettings::load_from(&file).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&settings).unwrap());
        // Edited by hand: a value it cannot read keeps its default, the rest still load.
        std::fs::write(&file, "[settings]\ngame = Poe3\nauto_update_schema = maybe\ntheme = light\n").unwrap();
        let edited = AppSettings::load_from(&file).unwrap();
        assert_eq!((edited.game, edited.auto_update_schema, edited.theme.as_str()), (Game::Poe2, true, "light"));
        assert!(edited.recent_files.is_empty());
        std::fs::write(&file, "[view]\n").unwrap();
        assert!(AppSettings::load_from(&file).is_none(), "a file with no settings section has none");
        let _ = std::fs::remove_file(&file);
    }
}

#[cfg(test)]
mod config_ini_tests {
    use super::*;

    /// A test, in cargo's `deps` folder, reads the settings the programs one folder up keep.
    #[test]
    fn tests_share_the_programs_config_ini() {
        let release = std::path::Path::new("target").join("release");
        assert_eq!(beside_the_programs(&release.join("deps")), release);
        assert_eq!(beside_the_programs(&release), release);
        assert_eq!(config_path().unwrap().parent().unwrap().file_name().unwrap(), std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().file_name().unwrap());
    }

    #[test]
    fn cache_limits_are_read_from_and_written_to_their_section() {
        use super::{read_config_section, CacheLimit};
        let line = |key: &str, value: &str| (key.to_string(), value.to_string());
        let read = CacheLimit::from_ini(&[line("materials_mb", "2048"), line("parsed_files", "many"), line("scenes", "0"), line("bundle_chunks_mb", "99999999999")]);
        let of = |limit: CacheLimit| read[limit as usize];
        assert_eq!([of(CacheLimit::Materials), of(CacheLimit::Parsed), of(CacheLimit::Scenes), of(CacheLimit::Chunks), of(CacheLimit::Files)], [2048, 32, 1, 8192, 96]);
        assert!(CacheLimit::ALL.iter().enumerate().all(|(i, limit)| *limit as usize == i && limit.info().range.contains(&limit.info().default)));

        let file = std::env::temp_dir().join(format!("ggpk_limits_{}.ini", std::process::id()));
        std::fs::write(&file, "[view]\nbloom = false\n").unwrap();
        CacheLimit::save_to(&file);
        // The app's own settings, saved after, leave the section as it is.
        AppSettings::default().save_to(&file);
        assert_eq!(CacheLimit::from_ini(&read_config_section(&file, "cache").unwrap()), CacheLimit::ALL.map(CacheLimit::get));
        assert_eq!(read_config_section(&file, "view").unwrap().len(), 1);
        std::fs::remove_file(&file).unwrap();
    }

    /// An INI file's section is read and written without disturbing the rest of the file.
    #[test]
    fn one_section_of_an_ini_file_leaves_the_rest_alone() {
        let text = "; a comment\n[other]\nkeep = 1\n\n[View]\n# note\nBloom = off\nlight = 1.5, 0.2\n[last]\nx = y\n";
        assert_eq!(ini_section(text, "view").unwrap(), vec![("bloom".to_string(), "off".to_string()), ("light".to_string(), "1.5, 0.2".to_string())]);
        assert_eq!(ini_section(text, "missing"), None);
        let written = with_ini_section(text, "view", &[("a".into(), "b".into())]);
        assert_eq!(written, "; a comment\n[other]\nkeep = 1\n\n[view]\na = b\n[last]\nx = y\n");
        assert_eq!(with_ini_section("", "view", &[("a".into(), "b".into())]), "[view]\na = b\n");
        assert_eq!(with_ini_section("[x]\ny = 1\n", "view", &[("a".into(), "b".into())]), "[x]\ny = 1\n\n[view]\na = b\n");
    }
}
