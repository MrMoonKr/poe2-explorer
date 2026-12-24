//! Read-only access to a game install for the data export, over whichever of
//! GGPK, a Steam `Bundles2` folder or the patch CDN is available.

use crate::bundles::cdn::CdnBundleLoader;
use crate::bundles::index::{fnv1a64, murmur_hash64a, Index};
use crate::bundles::steam::SteamBundleLoader;
use crate::dat::relational::FileSource;
use crate::ggpk::reader::GgpkReader;
use std::sync::Arc;

pub struct GameFiles {
    pub reader: Option<Arc<GgpkReader>>,
    pub index: Arc<Index>,
    pub steam: Option<SteamBundleLoader>,
    pub cdn: Option<CdnBundleLoader>,
}

impl GameFiles {
    pub fn new(
        reader: Option<Arc<GgpkReader>>,
        index: Arc<Index>,
        steam: Option<SteamBundleLoader>,
        cdn: Option<CdnBundleLoader>,
    ) -> Self {
        Self { reader, index, steam, cdn }
    }

    /// Index entry for a path. The index keys files by the hash of the
    /// lower-cased path, with two hash functions in circulation.
    pub fn lookup(&self, path: &str) -> Option<&crate::bundles::index::FileInfo> {
        if path.is_empty() {
            return None;
        }
        let lower = path.to_ascii_lowercase();
        [murmur_hash64a(lower.as_bytes()), fnv1a64(lower.as_bytes()), fnv1a64(path.as_bytes())]
            .iter()
            .find_map(|h| self.index.files.get(h))
            .filter(|f| f.path.eq_ignore_ascii_case(path))
    }

    pub fn exists(&self, path: &str) -> bool {
        self.lookup(path).is_some()
    }

    /// The patch these files are from: the CDN's, else the one the install's client log names.
    pub fn patch(&self) -> Option<String> {
        match &self.cdn {
            Some(cdn) => Some(cdn.patch_version().to_string()),
            None => self.install_root().as_deref().and_then(super::detect_version),
        }
    }

    /// The folder the game is installed in, when these files come from one.
    pub fn install_root(&self) -> Option<std::path::PathBuf> {
        let beside_ggpk = self.reader.as_deref().and_then(|r| r.path().parent().map(|p| p.to_path_buf()));
        beside_ggpk.or_else(|| self.steam.as_ref().map(|s| s.game_root()))
    }

    /// Every indexed path under `prefix` (case-insensitive), sorted.
    pub fn list_dir(&self, prefix: &str) -> Vec<String> {
        let lower = prefix.to_ascii_lowercase();
        let mut out: Vec<String> = self
            .index
            .files
            .values()
            .filter(|f| f.path.to_ascii_lowercase().starts_with(&lower))
            .map(|f| f.path.clone())
            .collect();
        out.sort();
        out
    }

    fn read(&self, info: &crate::bundles::index::FileInfo) -> Option<Vec<u8>> {
        crate::bundles::extract::read_file(info, &self.index, self.reader.as_deref(), self.steam.as_ref(), self.cdn.as_ref()).ok()
    }
}

impl GameFiles {
    /// Several files at once, read in bundle order so a set scattered over many
    /// bundles opens each one once. Paths not in the index are left out.
    pub fn fetch_many(&self, paths: &[String]) -> std::collections::HashMap<String, Vec<u8>> {
        let mut located: Vec<_> = paths.iter().filter_map(|path| Some((path, self.lookup(path)?))).collect();
        located.sort_by_key(|(_, info)| (info.bundle_index, info.file_offset));
        located
            .into_iter()
            .filter_map(|(path, info)| Some((path.clone(), self.read(info)?)))
            .collect()
    }
}

impl FileSource for GameFiles {
    fn fetch(&self, path: &str) -> Option<Vec<u8>> {
        self.read(self.lookup(path)?)
    }
}
