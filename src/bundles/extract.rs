//! Reading single files out of the bundle system, from whichever source holds them.

use super::bundle::{Bundle, ReadSeek};
use super::cdn::CdnBundleLoader;
use super::index::{BundleInfo, FileInfo, Index, GGPK_LOOSE_FILE_SENTINEL};
use super::steam::{SteamBundleLoader, LOOSE_FILE_SENTINEL};
use crate::ggpk::reader::GgpkReader;
use std::collections::HashMap;
use std::io::{self, Cursor};
use std::sync::Arc;

/// A file's entry by its path, with either slash and in any case.
pub fn find_file_info_by_path<'a>(index: &'a Index, path: &str) -> Option<&'a FileInfo> {
    let path = clean_path(path);
    find_listed(index, &path).or_else(|| index.oddly_keyed(&path)).or_else(|| find_unlisted(index, &path))
}

/// Synchronously extracts one file from the bundle system.
pub fn extract_bundle_file_sync(
    file_info: &FileInfo,
    index: &Index,
    reader: Option<&GgpkReader>,
    steam_loader: Option<&SteamBundleLoader>,
) -> Option<Vec<u8>> {
    if file_info.bundle_index == LOOSE_FILE_SENTINEL {
        let path = steam_loader?.loose_file_path(&file_info.path)?;
        return std::fs::read(path).ok();
    }
    if file_info.bundle_index == GGPK_LOOSE_FILE_SENTINEL {
        return read_ggpk_record(reader?, &file_info.path);
    }
    let bundle = index.bundles.get(file_info.bundle_index as usize)?;
    read_from_bundle(index, file_info, || open_bundle(bundle, reader, steam_loader)).ok()
}

/// A file's entry found by its path's hash alone, without the look `find_file_info_by_path` takes at files keyed by some other hash.
pub fn find_by_hash<'a>(index: &'a Index, path: &str) -> Option<&'a FileInfo> {
    let path = clean_path(path);
    find_listed(index, &path).or_else(|| find_unlisted(index, &path))
}

/// The path with single forward slashes.
fn clean_path(path: &str) -> std::borrow::Cow<'_, str> {
    if !path.contains('\\') && !path.contains("//") {
        return path.into();
    }
    let mut clean = String::with_capacity(path.len());
    for c in path.chars().map(|c| if c == '\\' { '/' } else { c }) {
        if !(c == '/' && clean.ends_with('/')) {
            clean.push(c);
        }
    }
    clean.into()
}

fn find_listed<'a>(index: &'a Index, path: &str) -> Option<&'a FileInfo> {
    use super::index::{fnv1a64, murmur_hash64a};
    let lower = path.to_ascii_lowercase();
    let hashes = [murmur_hash64a(lower.as_bytes()), fnv1a64(lower.as_bytes()), murmur_hash64a(path.as_bytes()), fnv1a64(path.as_bytes())];
    hashes.iter().filter_map(|hash| index.files.get(hash)).find(|f| f.path.eq_ignore_ascii_case(path))
}

fn find_unlisted<'a>(index: &'a Index, path: &str) -> Option<&'a FileInfo> {
    index.unlisted(super::index::murmur_hash64a(path.to_ascii_lowercase().as_bytes()))
}

/// Files read one at a time by path, with the folders that hold them.
pub struct FileByFile<'i> {
    index: &'i Index,
    reader: Option<&'i GgpkReader>,
    steam_loader: Option<&'i SteamBundleLoader>,
    lists: std::sync::Mutex<std::collections::HashMap<String, Vec<(String, bool)>>>,
}

impl<'i> FileByFile<'i> {
    pub fn new(index: &'i Index, reader: Option<&'i GgpkReader>, steam_loader: Option<&'i SteamBundleLoader>) -> Self {
        Self { index, reader, steam_loader, lists: Default::default() }
    }

    pub fn holds(&self, path: &str) -> bool {
        find_by_hash(self.index, path).is_some()
    }

    /// What a folder holds directly, by name in the order Windows lists an NTFS folder (case ignored), each with whether it is a folder.
    pub fn list(&self, folder: &str) -> Vec<(String, bool)> {
        let folder = folder.replace('\\', "/");
        let folder = folder.trim_matches('/');
        let key = folder.to_ascii_lowercase();
        if let Ok(lists) = self.lists.lock() {
            if let Some(cached) = lists.get(&key) {
                return cached.clone();
            }
        }
        let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let mut entries: std::collections::BTreeMap<String, (String, bool)> = std::collections::BTreeMap::new();
        for file in self.index.files.values() {
            let Some(rest) = file.path.get(..prefix.len()).filter(|head| head.eq_ignore_ascii_case(&prefix)).map(|_| &file.path[prefix.len()..]) else { continue };
            let (name, folder) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };
            if !name.is_empty() {
                entries.entry(name.to_uppercase()).or_insert_with(|| (name.to_string(), folder));
            }
        }
        let result: Vec<(String, bool)> = entries.into_values().collect();
        if let Ok(mut lists) = self.lists.lock() {
            lists.insert(key, result.clone());
        }
        result
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        extract_bundle_file_sync(find_by_hash(self.index, path)?, self.index, self.reader, self.steam_loader)
    }
}

/// The chunk size every bundle seen so far uses, for weighing a read before its header is known.
const USUAL_CHUNK: usize = 256 * 1024;

fn bundle_candidates(name: &str) -> [String; 4] {
    [format!("Bundles2/{name}.bundle.bin"), format!("Bundles2/{name}"), format!("{name}.bundle.bin"), name.to_string()]
}

/// Many files at once, each bundle decompressed once and the bundles read in parallel; in the order asked, `None` where a file is missing.
pub fn extract_many(paths: &[String], index: &Index, reader: Option<&GgpkReader>, steam_loader: Option<&SteamBundleLoader>) -> Vec<Option<Vec<u8>>> {
    use rayon::prelude::*;
    let infos: Vec<Option<&FileInfo>> = paths.iter().map(|path| find_by_hash(index, path)).collect();
    let mut by_bundle: std::collections::HashMap<u32, Vec<usize>> = std::collections::HashMap::new();
    for (i, info) in infos.iter().enumerate() {
        if let Some(info) = info {
            by_bundle.entry(info.bundle_index).or_default().push(i);
        }
    }
    // Bundles fewer than the cores leave some idle unless each is shared out too.
    let few = by_bundle.len() < rayon::current_num_threads() / 2;
    let read: Vec<(usize, Vec<u8>)> = by_bundle
        .into_par_iter()
        .flat_map_iter(|(bundle, wanted)| {
            let loose = matches!(bundle, GGPK_LOOSE_FILE_SENTINEL | LOOSE_FILE_SENTINEL);
            // Files that lie in a small part of the bundle cost less read from there than the whole bundle does.
            let apart = !loose && index.bundles.get(bundle as usize).is_some_and(|b| {
                let touched = shared_chunks(wanted.iter().filter_map(|&i| infos[i]), USUAL_CHUNK).len() * USUAL_CHUNK;
                touched < b.uncompressed_size as usize / 2
            });
            let unpacked = match loose || apart {
                true => None,
                false if few => decompress_bundle_parallel(bundle, index, reader, steam_loader),
                false => decompress_bundle(bundle, index, reader, steam_loader),
            };
            let mut together = match index.bundles.get(bundle as usize).filter(|_| apart) {
                Some(info) => {
                    let files: Vec<&FileInfo> = wanted.iter().filter_map(|&i| infos[i]).collect();
                    read_together(index, bundle, &files, || open_bundle(info, reader, steam_loader))
                }
                None => Vec::new(),
            }
            .into_iter();
            wanted
                .into_iter()
                .filter_map(|i| {
                    let part = together.next().flatten();
                    let info = infos[i]?;
                    let data = match &unpacked {
                        Some(unpacked) => slice_file(unpacked, info)?.to_vec(),
                        None if loose => read_file(info, index, reader, steam_loader, None).ok()?,
                        None if part.is_some() => part?,
                        None if apart => extract_bundle_file_sync(info, index, reader, steam_loader).or_else(|| reader.and_then(|r| read_ggpk_record(r, &info.path)))?,
                        None => reader.and_then(|r| read_ggpk_record(r, &info.path))?,
                    };
                    Some((i, data))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let mut out = vec![None; paths.len()];
    for (i, data) in read {
        out[i] = Some(data);
    }
    out
}

/// One compressed bundle to read parts of, from the GGPK if it has it, else the Steam install.
fn open_bundle<'a>(bundle: &BundleInfo, reader: Option<&'a GgpkReader>, steam_loader: Option<&SteamBundleLoader>) -> Option<Box<dyn ReadSeek + 'a>> {
    if let Some(slice) = reader.and_then(|r| bundle_candidates(&bundle.name).iter().find_map(|c| read_ggpk_slice(r, c))) {
        return Some(Box::new(Cursor::new(slice)));
    }
    Some(Box::new(steam_loader?.open_bundle(&bundle.name).ok()?))
}

/// A file larger than this is read past the chunk cache, which it would empty of everything else.
const MOST_CACHED_FILE: usize = 16 << 20;

/// A compressed bundle opened the first time something has to be read from it, and only once.
struct Source<'a, F> {
    open: F,
    opened: Option<Box<dyn ReadSeek + 'a>>,
}

impl<'a, F: FnMut() -> Option<Box<dyn ReadSeek + 'a>>> Source<'a, F> {
    fn new(open: F) -> Self {
        Self { open, opened: None }
    }

    fn raw(&mut self) -> io::Result<&mut Box<dyn ReadSeek + 'a>> {
        if self.opened.is_none() {
            self.opened = (self.open)();
        }
        self.opened.as_mut().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no source holds the bundle"))
    }

    fn header(&mut self, index: &Index, bundle: u32) -> io::Result<Arc<Bundle>> {
        if let Some(header) = index.chunks.header(bundle) {
            return Ok(header);
        }
        let header = Arc::new(Bundle::read_header(self.raw()?)?);
        index.chunks.keep_header(bundle, header.clone());
        Ok(header)
    }

    /// The chunks of `wanted`, which runs upward, each run that is not held already decompressed in one go; `keep` holds those for the next read.
    fn chunks(&mut self, index: &Index, bundle: u32, header: &Bundle, wanted: &[usize], keep: bool) -> io::Result<HashMap<usize, Arc<Vec<u8>>>> {
        let (size, chunk) = (header.uncompressed_size as usize, header.chunk_size as usize);
        let held = index.chunks.chunks(bundle, wanted.iter().copied());
        let missing: Vec<usize> = wanted.iter().zip(&held).filter(|(_, held)| held.is_none()).map(|(&at, _)| at).collect();
        let mut found: HashMap<usize, Arc<Vec<u8>>> = wanted.iter().zip(held).filter_map(|(&at, held)| Some((at, held?))).collect();
        for run in missing.chunk_by(|a, b| a + 1 == *b) {
            let at = run[0] * chunk;
            let read = header.decompress_range(self.raw()?, at, size.min((run[run.len() - 1] + 1) * chunk) - at)?;
            for (&at, data) in run.iter().zip(read.chunks(chunk)) {
                let data = Arc::new(data.to_vec());
                if keep {
                    index.chunks.keep_chunk(bundle, at, data.clone());
                }
                found.insert(at, data);
            }
        }
        Ok(found)
    }
}

/// The chunks a file lies in, when they are `chunk` bytes long.
fn chunks_of(file: &FileInfo, chunk: usize) -> std::ops::Range<usize> {
    let (start, len) = (file.file_offset as usize, file.file_size as usize);
    match len {
        0 => 0..0,
        _ => start / chunk..(start + len - 1) / chunk + 1,
    }
}

/// The chunks any of the files lie in, once each and upward.
fn shared_chunks<'f>(files: impl Iterator<Item = &'f FileInfo>, chunk: usize) -> Vec<usize> {
    let mut wanted: Vec<usize> = files.flat_map(|file| chunks_of(file, chunk)).collect();
    wanted.sort_unstable();
    wanted.dedup();
    wanted
}

/// A file out of the chunks it lies in.
fn join_chunks(file: &FileInfo, chunk: usize, chunks: &HashMap<usize, Arc<Vec<u8>>>) -> Option<Vec<u8>> {
    let (start, len) = (file.file_offset as usize, file.file_size as usize);
    let mut out = Vec::with_capacity(len);
    for i in chunks_of(file, chunk) {
        let (data, at) = (chunks.get(&i)?, i * chunk);
        out.extend_from_slice(data.get(start.saturating_sub(at)..(start + len - at).min(data.len()))?);
    }
    Some(out)
}

/// One file out of its bundle, reading only the chunks that hold it and are not held already; `open` gives the compressed bundle when it is needed.
fn read_from_bundle<'a>(index: &Index, file: &FileInfo, open: impl FnMut() -> Option<Box<dyn ReadSeek + 'a>>) -> io::Result<Vec<u8>> {
    let (start, len) = (file.file_offset as usize, file.file_size as usize);
    let mut source = Source::new(open);
    let header = source.header(index, file.bundle_index)?;
    let chunk = header.chunk_size as usize;
    if len == 0 || len > MOST_CACHED_FILE || chunk == 0 || start + len > header.uncompressed_size as usize {
        return header.decompress_range(source.raw()?, start, len);
    }
    let wanted: Vec<usize> = chunks_of(file, chunk).collect();
    let chunks = source.chunks(index, file.bundle_index, &header, &wanted, true)?;
    join_chunks(file, chunk, &chunks).ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "File past the bundle's chunks"))
}

/// Several files of one bundle, each chunk they share decompressed once; `None` for one that cannot be read this way.
fn read_together<'a>(index: &Index, bundle: u32, files: &[&FileInfo], open: impl FnMut() -> Option<Box<dyn ReadSeek + 'a>>) -> Vec<Option<Vec<u8>>> {
    let mut source = Source::new(open);
    let read = |source: &mut Source<'a, _>| -> Option<Vec<Option<Vec<u8>>>> {
        let header = source.header(index, bundle).ok()?;
        let chunk = Some(header.chunk_size as usize).filter(|&chunk| chunk > 0)?;
        let inside = |file: &FileInfo| u64::from(file.file_offset) + u64::from(file.file_size) <= u64::from(header.uncompressed_size);
        let wanted = shared_chunks(files.iter().copied().filter(|file| inside(file)), chunk);
        let chunks = source.chunks(index, bundle, &header, &wanted, wanted.len() * chunk <= MOST_CACHED_FILE).ok()?;
        Some(files.iter().map(|file| join_chunks(file, chunk, &chunks).filter(|_| inside(file))).collect())
    };
    read(&mut source).unwrap_or_else(|| vec![None; files.len()])
}

/// Decompresses a whole bundle (the raw payload for `bundle_index`) on the calling thread, for callers that share many bundles out.
pub fn decompress_bundle(
    bundle_index: u32,
    index: &Index,
    reader: Option<&GgpkReader>,
    steam_loader: Option<&SteamBundleLoader>,
) -> Option<Vec<u8>> {
    let bundle_info = index.bundles.get(bundle_index as usize)?;
    unpack_whole(bundle_info, reader, steam_loader, Bundle::decompress_from_slice)
}

/// As `decompress_bundle`, but on every core.
pub fn decompress_bundle_parallel(bundle_index: u32, index: &Index, reader: Option<&GgpkReader>, steam_loader: Option<&SteamBundleLoader>) -> Option<Vec<u8>> {
    unpack_whole(index.bundles.get(bundle_index as usize)?, reader, steam_loader, Bundle::decompress_parallel)
}

fn unpack_whole(bundle: &BundleInfo, reader: Option<&GgpkReader>, steam_loader: Option<&SteamBundleLoader>, unpack: fn(&Bundle, &[u8]) -> io::Result<Vec<u8>>) -> Option<Vec<u8>> {
    let unpack = |raw: &[u8]| unpack(&Bundle::read_header(Cursor::new(raw)).ok()?, raw).ok();
    if let Some(slice) = reader.and_then(|r| bundle_candidates(&bundle.name).iter().find_map(|c| read_ggpk_slice(r, c))) {
        return unpack(slice);
    }
    unpack(&steam_loader?.fetch_bundle(&bundle.name).ok()?)
}

/// The viewer's read of a file: the GGPK or Steam install first, then the
/// patch CDN, and last the GGPK's own copy of the file outside any bundle.
/// Blocks on the network when it reaches the CDN, so call it off the UI thread.
pub fn read_file(
    file_info: &FileInfo,
    index: &Index,
    reader: Option<&GgpkReader>,
    steam_loader: Option<&SteamBundleLoader>,
    cdn_loader: Option<&CdnBundleLoader>,
) -> Result<Vec<u8>, String> {
    if file_info.bundle_index == LOOSE_FILE_SENTINEL {
        let steam = steam_loader.ok_or_else(|| format!("No Steam install to read {} from", file_info.path))?;
        let path = steam
            .loose_file_path(&file_info.path)
            .ok_or_else(|| format!("Loose file not found on disk: {}", file_info.path))?;
        return std::fs::read(&path).map_err(|e| format!("Failed to read loose file: {}", e));
    }
    if file_info.bundle_index == GGPK_LOOSE_FILE_SENTINEL {
        return reader
            .and_then(|r| read_ggpk_record(r, &file_info.path))
            .ok_or_else(|| format!("Failed to read loose GGPK file: {}", file_info.path));
    }
    let bundle_info = index
        .bundles
        .get(file_info.bundle_index as usize)
        .ok_or_else(|| format!("No bundle {} in the index for {}", file_info.bundle_index, file_info.path))?;

    let mut cdn_error = None;
    let read = read_from_bundle(index, file_info, || {
        open_bundle(bundle_info, reader, steam_loader).or_else(|| match cdn_loader {
            Some(cdn) => {
                println!("Bundle missing from GGPK. Attempting CDN fetch for: {}", bundle_info.name);
                cdn.open_bundle(&bundle_info.name)
                    .map_err(|e| cdn_error = Some(format!("CDN fetch failed: {}", e)))
                    .ok()
            }
            None => {
                cdn_error = Some("bundle not in the install and no CDN loader".to_string());
                None
            }
        })
    });
    let unpack_error = match read {
        Ok(data) => return Ok(data),
        Err(e) => Some(e).filter(|e| e.kind() != io::ErrorKind::NotFound),
    };

    // Some GGPKs still carry the file itself outside its bundle.
    if let Some(data) = reader.and_then(|r| read_ggpk_record(r, &file_info.path)) {
        let size = file_info.file_size as usize;
        return match data.get(..size) {
            Some(file) => Ok(file.to_vec()),
            None => Err(format!("Decompressed bounds check failed for '{}'", file_info.path)),
        };
    }

    let mut msg = format!("Failed to load or decompress data for '{}' (bundle not found and GGPK lookup failed)", file_info.path);
    if let Some(e) = cdn_error {
        msg = format!("{}: {}", msg, e);
    }
    if let Some(e) = unpack_error {
        msg = format!("{}: {}", msg, e);
    }
    Err(msg)
}

/// DAT-stored texture paths under `Art/2DArt/UIImages/...` (group
/// backgrounds, node frames) are missing a `Textures/Interface/2D/` segment
/// that the actual bundle path has — confirmed against the real index:
/// `Art/2DArt/UIImages/InGame/PassiveSkillScreenGroupBackgroundSmall` in the
/// DAT resolves to
/// `Art/Textures/Interface/2D/2DArt/UIImages/InGame/PassiveSkillScreenGroupBackgroundSmall.dds`
/// on disk. Icon (`SkillIcons`) and connector (`PassiveTree`) paths don't
/// need this — only try it for the `UIImages` case.
pub fn dds_path_candidates(path: &str) -> Vec<String> {
    let mut candidates = vec![path.to_string(), format!("{}.dds", path)];
    let lower = path.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("art/2dart/uiimages") {
        let suffix = &path[path.len() - rest.len()..];
        let corrected = format!("Art/Textures/Interface/2D/2DArt/UIImages{}", suffix);
        candidates.push(format!("{}.dds", corrected));
        candidates.push(corrected);
    }
    candidates
}

/// Index entry for a DAT-style texture path (with or without `.dds`, with or
/// without the `Textures/Interface/2D` segment).
pub fn resolve_texture_path<'a>(index: &'a Index, path: &str) -> Option<&'a FileInfo> {
    dds_path_candidates(path)
        .iter()
        .find_map(|candidate| find_file_info_by_path(index, candidate))
}

fn read_ggpk_slice<'a>(reader: &'a GgpkReader, path: &str) -> Option<&'a [u8]> {
    let rec = reader.read_file_by_path(path).ok().flatten()?;
    reader.get_data_slice(rec.data_offset, rec.data_length).ok()
}

fn read_ggpk_record(reader: &GgpkReader, path: &str) -> Option<Vec<u8>> {
    read_ggpk_slice(reader, path).map(<[u8]>::to_vec)
}

fn slice_file<'a>(bundle: &'a [u8], file_info: &FileInfo) -> Option<&'a [u8]> {
    let start = file_info.file_offset as usize;
    bundle.get(start..start + file_info.file_size as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_of(paths: &[&str]) -> Index {
        let files = paths
            .iter()
            .map(|p| {
                let hash = super::super::index::murmur_hash64a(p.to_ascii_lowercase().as_bytes());
                (hash, FileInfo { path_hash: hash, bundle_index: 0, file_offset: 0, file_size: 0, path: p.to_string() })
            })
            .collect();
        Index { files, ..Index::default() }
    }

    #[test]
    fn a_path_is_found_by_its_hash_with_either_slash_and_any_case() {
        let index = index_of(&["art/models/misc/shrines/ritualshrine/ritualshrine_01.sm"]);
        assert!(find_by_hash(&index, "Art\\Models\\Misc\\Shrines\\RitualShrine\\RitualShrine_01.sm").is_some());
        assert!(find_by_hash(&index, "Art/Models/Misc/Shrines/RitualShrine/RitualShrine_01.sm").is_some());
        assert!(find_by_hash(&index, "Art/Models/Misc/Shrines//RitualShrine/RitualShrine_01.sm").is_some(), "a doubled slash is one");
        assert!(find_by_hash(&index, "art/models/misc/shrines/ritualshrine/ritualshrine_02.sm").is_none());
    }

    #[test]
    fn a_file_keyed_by_its_cased_name_is_found_in_any_case() {
        let path = "Art/Models/Old.sm";
        let hash = super::super::index::fnv1a64(path.as_bytes());
        let mut index = index_of(&["art/other.sm"]);
        index.files.insert(hash, FileInfo { path_hash: hash, bundle_index: 0, file_offset: 5, file_size: 0, path: path.to_string() });
        assert_eq!(find_file_info_by_path(&index, "art/models/OLD.sm").map(|f| f.file_offset), Some(5));
        assert!(find_file_info_by_path(&index, "art/models/older.sm").is_none());
        assert!(find_file_info_by_path(&index, "").is_none());
    }

    /// Files close together share chunks, which count once however many lie in them; an empty file takes none.
    #[test]
    fn chunks_shared_by_files_count_once() {
        let file = |file_offset: usize, file_size: usize| FileInfo { path_hash: 0, bundle_index: 0, file_offset: file_offset as u32, file_size: file_size as u32, path: String::new() };
        let small: Vec<FileInfo> = (0..64).rev().map(|i| file(i * 1024, 1024)).collect();
        assert_eq!(shared_chunks(small.iter(), USUAL_CHUNK), [0]);
        let spread = [file(9 * 100, 50), file(250, 100), file(50, 100), file(500, 0), file(300, 100)];
        assert_eq!(shared_chunks(spread.iter(), 100), [0, 1, 2, 3, 9]);
        let chunks: HashMap<usize, Arc<Vec<u8>>> = (0..4).map(|i| (i, Arc::new((0..100).map(|k| (i * 100 + k) as u8).collect()))).collect();
        assert_eq!(join_chunks(&spread[1], 100, &chunks), Some((250..350).map(|k| k as u8).collect()));
        assert_eq!(join_chunks(&spread[3], 100, &chunks), Some(Vec::new()));
        assert_eq!(join_chunks(&spread[0], 100, &chunks), None);
    }

    /// Needs an install configured in the app settings.
    #[test]
    #[ignore]
    fn files_read_together_have_the_bytes_of_the_whole_bundle() {
        let (reader, steam, index) = crate::parsers::real_install();
        let (reader, steam) = (reader.as_ref(), steam.as_ref());
        let mut by_bundle: HashMap<u32, Vec<&FileInfo>> = HashMap::new();
        for file in index.files.values().filter(|f| !f.path.is_empty() && (f.bundle_index as usize) < index.bundles.len()) {
            by_bundle.entry(file.bundle_index).or_default().push(file);
        }
        let mut bundles: Vec<(u32, Vec<&FileInfo>)> = by_bundle.into_iter().filter(|(b, files)| files.len() > 100 && index.bundles[*b as usize].uncompressed_size > 8 << 20).collect();
        bundles.sort_unstable_by_key(|(bundle, _)| *bundle);
        let mut checked = 0;
        for (bundle, files) in bundles.iter_mut().step_by(400) {
            files.sort_unstable_by_key(|f| (f.file_offset, f.path_hash));
            // Neighbours, a gap, then every tenth, out of order.
            let picked: Vec<&FileInfo> = files[..20].iter().chain(files[40..].iter().step_by(10).take(20)).rev().copied().collect();
            let Some(whole) = decompress_bundle(*bundle, &index, reader, steam) else { continue };
            // Twice: the second time from the chunks the first one held.
            for _ in 0..2 {
                let read = read_together(&index, *bundle, &picked, || open_bundle(&index.bundles[*bundle as usize], reader, steam));
                for (file, read) in picked.iter().zip(read) {
                    assert_eq!(read.as_deref(), slice_file(&whole, file), "{}", file.path);
                    checked += 1;
                }
            }
        }
        assert!(checked > 200, "only {checked} files could be read");
    }

    /// Needs an install configured in the app settings.
    #[test]
    #[ignore]
    fn a_part_read_gives_the_bytes_of_the_whole_bundle() {
        let (reader, steam, index) = crate::parsers::real_install();
        let (reader, steam) = (reader.as_ref(), steam.as_ref());
        let mut files: Vec<&FileInfo> = index.files.values().filter(|f| f.file_size > 0 && !f.path.is_empty() && (f.bundle_index as usize) < index.bundles.len()).collect();
        files.sort_unstable_by_key(|f| f.path_hash);
        let sample: Vec<&FileInfo> = files.iter().step_by(files.len() / 40).copied().collect();
        let paths: Vec<String> = sample.iter().map(|f| f.path.clone()).collect();
        let many = extract_many(&paths, &index, reader, steam);
        let one_by_one = FileByFile::new(&index, reader, steam);
        let mut checked = 0;
        for (file, many) in sample.iter().zip(many) {
            let Some(whole) = decompress_bundle(file.bundle_index, &index, reader, steam) else { continue };
            let expected = slice_file(&whole, file).map(<[u8]>::to_vec);
            assert!(expected.is_some(), "{}", file.path);
            assert_eq!(extract_bundle_file_sync(file, &index, reader, steam), expected, "{}", file.path);
            assert_eq!(read_file(file, &index, reader, steam, None).ok(), expected, "{}", file.path);
            assert_eq!(one_by_one.read(&file.path), expected, "{}", file.path);
            assert_eq!(decompress_bundle_parallel(file.bundle_index, &index, reader, steam).as_ref(), Some(&whole), "{}", file.path);
            assert_eq!(many, expected, "{}", file.path);
            checked += 1;
        }
        assert!(checked > 20, "only {checked} files could be read");
    }

    #[test]
    fn a_folder_lists_its_files_and_folders_once_each_in_name_order() {
        let index = index_of(&["art/b.dds", "art/A.dds", "art/sub/c.dds", "art/sub/d.dds", "artwork/e.dds"]);
        let files = FileByFile::new(&index, None, None);
        let names = |folder: &str| files.list(folder);
        assert_eq!(names("Art"), [("A.dds".to_string(), false), ("b.dds".to_string(), false), ("sub".to_string(), true)]);
        assert_eq!(names("art\\sub\\"), [("c.dds".to_string(), false), ("d.dds".to_string(), false)]);
        assert!(names("missing").is_empty());
    }
}
