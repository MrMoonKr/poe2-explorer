use std::io::{self, Cursor, Read};
use byteorder::{ByteOrder, LittleEndian};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use serde::{Serialize, Deserialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleInfo {
    pub name: String,
    pub uncompressed_size: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileInfo {
    pub path_hash: u64,
    pub bundle_index: u32,
    pub file_offset: u32,
    pub file_size: u32,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryInfo {
    pub path_hash: u64,
    pub offset: u32,
    pub size: u32,
    pub recursive_size: u32,
}

/// Files by the hash of their path.
pub type FileMap = HashMap<u64, FileInfo, PathHashes>;

/// Hashes keys that are hashes already with one multiplication, by a number of each map's own: were it the same for all,
/// filling one map in another's order, as reading a saved index does, would crowd its entries together.
#[derive(Debug, Clone, Copy)]
pub struct PathHashes(u64);

impl Default for PathHashes {
    fn default() -> Self {
        Self(std::hash::RandomState::new().hash_one(0u64) | 1)
    }
}

impl BuildHasher for PathHashes {
    type Hasher = PathHasher;

    fn build_hasher(&self) -> PathHasher {
        PathHasher { factor: self.0, hash: 0 }
    }
}

pub struct PathHasher {
    factor: u64,
    hash: u64,
}

impl Hasher for PathHasher {
    fn finish(&self) -> u64 {
        self.hash
    }

    fn write(&mut self, bytes: &[u8]) {
        self.write_u64(fnv1a64(bytes));
    }

    fn write_u64(&mut self, key: u64) {
        self.hash = (self.hash ^ key).wrapping_mul(self.factor);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Index {
    pub bundles: Vec<BundleInfo>,
    pub files: FileMap,
    /// Streamed files no stub names, such as each area's colour table, reached only by their path's hash.
    pub unnamed: FileMap,
    /// The hidden Vulkan shaders, by the hash of their path and without it, for drawing with the game's own shaders.
    #[serde(skip)]
    pub hidden: Vec<FileInfo>,
    /// Keys of the files not under the hash of their lowercase path, by that hash; made at the first look and to be reset when a path changes.
    #[serde(skip)]
    pub odd_keys: std::sync::OnceLock<HashMap<u64, u64>>,
    /// Chunks of the bundles read so far.
    #[serde(skip)]
    pub chunks: super::chunk_cache::ChunkCache,
}

/// Sentinel bundle_index value meaning "read this file as a loose FILE record
/// from the GGPK itself" (e.g. FMOD/*.bank, Media/*.bk2). Distinct from
/// `crate::bundles::steam::LOOSE_FILE_SENTINEL` (loose file on disk).
pub const GGPK_LOOSE_FILE_SENTINEL: u32 = u32::MAX - 1;

/// Since PoE 2 1.0 a streamed texture's full mips sit in one of these, best quality first, and the main index keeps only its `.dds.header` stub.
const STREAMED_TEXTURE_INDEXES: [&str; 2] = ["_.index.high.bin", "_.index.low.bin"];


#[derive(Debug, Clone, Copy, PartialEq)]
enum HashAlgorithm {
    Murmur64A,
    Fnv1a,
    Unknown,
}

impl Index {
    pub fn read(data: &[u8]) -> io::Result<Self> {
        Self::read_index(data, false)
    }

    /// What `read` then `drop_shader_cache` give, without naming the shaders first.
    pub fn read_without_shader_cache(data: &[u8]) -> io::Result<Self> {
        Self::read_index(data, true)
    }

    fn read_index(data: &[u8], drop_shaders: bool) -> io::Result<Self> {
        let mut cursor = Cursor::new(data);
        let bundles = read_bundle_list(&mut cursor)?;
        let file_count = read_i32(&mut cursor)?.max(0) as usize;
        let from = cursor.position() as usize;
        let entries = file_count
            .checked_mul(FILE_ENTRY)
            .and_then(|len| data.get(from..from.checked_add(len)?))
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "File list past the index's end"))?;
        cursor.set_position((from + entries.len()) as u64);
        println!("Index::read: Found {} files", file_count);

        let directory_count = read_i32(&mut cursor)?;
        if directory_count < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Negative directory count"));
        }
        let mut directories = Vec::with_capacity(directory_count as usize);
        
        for _ in 0..directory_count {
            let path_hash = read_u64(&mut cursor)?;
            let offset = read_u32(&mut cursor)?;
            let size = read_u32(&mut cursor)?;
            let recursive_size = read_u32(&mut cursor)?;
            
            directories.push(DirectoryInfo { path_hash, offset, size, recursive_size });
        }
        
        let current_pos = cursor.position() as usize;
        let directory_bundle_data = &data[current_pos..];
        

        let hash_algo = if let Some(first_dir) = directories.first() {
             match first_dir.path_hash {
                 0xF42A94E69CFF42FE => {
                     println!("Index::read: Detected Hash Algorithm: Murmur64A");
                     HashAlgorithm::Murmur64A
                 },
                 0x07E47507B4A92E53 => {
                     println!("Index::read: Detected Hash Algorithm: FNV1a");
                     HashAlgorithm::Fnv1a
                 },
                 other => {
                     println!("Index::read: Unknown Hash Algorithm root hash: {:X}. Defaulting to fallback.", other);
                     HashAlgorithm::Unknown
                 },
             }
        } else {
             HashAlgorithm::Unknown
        };

        let dir_data = match crate::bundles::bundle::Bundle::read_header(Cursor::new(directory_bundle_data)) {
            Ok(bundle) => bundle.decompress_parallel(directory_bundle_data).unwrap_or_else(|e| {
                println!("Failed to decompress directory bundle: {}", e);
                Vec::new()
            }),
            Err(e) => {
                println!("Failed to read directory bundle header: {}", e);
                Vec::new()
            }
        };

        let mut index = Self { bundles, ..Self::default() };
        if hash_algo == HashAlgorithm::Murmur64A {
            index.name_files(entries, &directories, &dir_data, drop_shaders);
        } else {
            index.files = entries.as_chunks().0.iter().map(read_file_entry).map(|f| (f.path_hash, f)).collect();
            Self::parse_paths(&directories, &dir_data, &mut index.files, hash_algo);
            if drop_shaders {
                index.drop_shader_cache();
            }
        }
        let populated_count = index.files.values().filter(|f| !f.path.is_empty()).count();
        println!("Index::read: {}/{} files have paths", populated_count, index.files.len());
        Ok(index)
    }

    /// Fills the files in from their entries and the paths, whose hashes are the entries' keys.
    fn name_files(&mut self, entries: &[u8], directories: &[DirectoryInfo], dir_data: &[u8], drop_shaders: bool) {
        #[derive(Default)]
        struct Names {
            paths: Vec<(u64, String)>,
            /// Vulkan shaders: their key, and the hash of their lowercase path.
            hidden: Vec<(u64, u64)>,
            dropped: Vec<u64>,
        }
        let named: Vec<Names> = directories
            .par_iter()
            .map(|directory| {
                let mut names = Names::default();
                each_path(directory, dir_data, |path| {
                    let hash = murmur_hash64a(path);
                    let starts = |prefix: &[u8]| path.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix));
                    if !drop_shaders || !starts(b"shadercache") {
                        names.paths.push((hash, String::from_utf8_lossy(path).into_owned()));
                    } else if starts(b"shadercachevulkan/") {
                        names.hidden.push((hash, murmur_hash64a(&path.to_ascii_lowercase())));
                    } else {
                        names.dropped.push(hash);
                    }
                });
                names
            })
            .collect();

        type Keyed<V> = HashMap<u64, V, PathHashes>;
        let count = |of: fn(&Names) -> usize| named.iter().map(of).sum::<usize>();
        let mut paths: Keyed<String> = Keyed::with_capacity_and_hasher(count(|n| n.paths.len()), Default::default());
        let mut hidden: Keyed<u64> = Keyed::with_capacity_and_hasher(count(|n| n.hidden.len()), Default::default());
        let mut dropped: HashSet<u64, PathHashes> = HashSet::with_capacity_and_hasher(count(|n| n.dropped.len()), Default::default());
        for names in named {
            paths.extend(names.paths);
            hidden.extend(names.hidden);
            dropped.extend(names.dropped);
        }

        self.files.reserve(paths.len());
        for mut file in entries.as_chunks().0.iter().map(read_file_entry) {
            let key = file.path_hash;
            if let Some(path) = paths.remove(&key) {
                file.path = path;
            } else if let Some(path_hash) = hidden.remove(&key) {
                self.hidden.push(FileInfo { path_hash, ..file });
                continue;
            } else if dropped.contains(&key) {
                continue;
            } else if let Some(earlier) = self.files.get_mut(&key) {
                // Listed twice: the later entry counts, under the name the earlier one took.
                file.path = std::mem::take(&mut earlier.path);
            }
            self.files.insert(key, file);
        }
        self.hidden.sort_unstable_by_key(|f| f.path_hash);
    }

    /// The file at this path when it is keyed by neither hash of it, as where the key comes from a name in another case.
    pub fn oddly_keyed(&self, path: &str) -> Option<&FileInfo> {
        let lower_hash = |path: &str| murmur_hash64a(path.to_ascii_lowercase().as_bytes());
        let odd = self.odd_keys.get_or_init(|| {
            self.files
                .par_iter()
                .filter(|(_, f)| !f.path.is_empty())
                .map(|(key, f)| (lower_hash(&f.path), *key))
                .filter(|(hash, key)| hash != key)
                .collect()
        });
        self.files.get(odd.get(&lower_hash(path))?).filter(|f| f.path.eq_ignore_ascii_case(path))
    }

    /// The index of a GGPK with no bundles: every file is a record of its own.
    pub fn from_ggpk_records(reader: &crate::ggpk::reader::GgpkReader) -> Self {
        let mut index = Self::default();
        index.add_ggpk_loose_files(reader);
        index
    }

    /// Whether this index came from a GGPK with no bundles.
    pub fn is_pre_bundle(&self) -> bool {
        self.bundles.is_empty() && !self.files.is_empty()
    }

    /// Injects loose GGPK FILE records (FMOD/, Media/, root files, ...) into
    /// the index with `bundle_index = GGPK_LOOSE_FILE_SENTINEL` so they appear
    /// in the tree and can be viewed/exported. Idempotent: files already in
    /// the index (bundled or previously injected) are skipped.
    pub fn add_ggpk_loose_files(&mut self, reader: &crate::ggpk::reader::GgpkReader) -> usize {
        let mut added = 0;
        for (path, size) in reader.collect_loose_files() {
            if path.is_empty() {
                continue;
            }
            let lower = path.to_ascii_lowercase();
            let hash = murmur_hash64a(lower.as_bytes());
            if self.files.contains_key(&hash) {
                continue;
            }
            self.files.insert(hash, FileInfo {
                path_hash: hash,
                bundle_index: GGPK_LOOSE_FILE_SENTINEL,
                file_offset: 0,
                file_size: size.min(u32::MAX as u64) as u32,
                path,
            });
            added += 1;
        }
        added
    }

    /// Adds the full textures of the first streamed-texture index whose bundles are installed; `read` gives a `Bundles2` file's stored bytes.
    pub fn add_streamed_textures(&mut self, read: impl Fn(&str) -> Option<Vec<u8>>, has_bundle: impl Fn(&str) -> bool) -> usize {
        for name in STREAMED_TEXTURE_INDEXES {
            let Some(stored) = read(name) else { continue };
            let (bundles, files) = match read_streamed_index(&stored) {
                Ok(streamed) => streamed,
                Err(e) => {
                    println!("Could not read Bundles2/{}: {}", name, e);
                    continue;
                }
            };
            if !bundles.first().is_some_and(|bundle| has_bundle(&bundle.name)) {
                continue;
            }
            let added = self.name_streamed_textures(bundles, files);
            println!("Added {} streamed textures from Bundles2/{}", added, name);
            return added;
        }
        0
    }

    pub fn add_ggpk_streamed_textures(&mut self, reader: &crate::ggpk::reader::GgpkReader) -> usize {
        let record = |path: String| reader.read_file_by_path(&path).ok().flatten();
        self.add_streamed_textures(
            |name| record(format!("Bundles2/{}", name)).and_then(|r| reader.get_data_slice(r.data_offset, r.data_length).ok().map(<[u8]>::to_vec)),
            |bundle| record(format!("Bundles2/{}.bundle.bin", bundle)).is_some(),
        )
    }

    /// The streamed index lists no paths, so each texture takes the name of the `.dds.header` stub beside it; the rest are kept by hash.
    fn name_streamed_textures(&mut self, bundles: Vec<BundleInfo>, mut files: FileMap) -> usize {
        let first_bundle = self.bundles.len() as u32;
        self.bundles.extend(bundles);
        let named: Vec<(u64, String)> = self
            .files
            .values()
            .filter_map(|f| {
                let stub = f.path.len().checked_sub(".header".len())?;
                if !f.path.get(stub.checked_sub(".dds".len())?..)?.eq_ignore_ascii_case(".dds.header") {
                    return None;
                }
                let path = &f.path[..stub];
                let hash = murmur_hash64a(path.to_ascii_lowercase().as_bytes());
                (files.contains_key(&hash) && !self.files.contains_key(&hash)).then(|| (hash, path.to_string()))
            })
            .collect();
        let added = named.len();
        for (hash, path) in named {
            let streamed = files.remove(&hash).expect("named from the streamed list");
            self.files.insert(hash, FileInfo { bundle_index: first_bundle + streamed.bundle_index, path, ..streamed });
        }
        for (hash, streamed) in files {
            if !self.files.contains_key(&hash) {
                self.unnamed.insert(hash, FileInfo { bundle_index: first_bundle + streamed.bundle_index, path: String::new(), ..streamed });
            }
        }
        added
    }

    pub fn save_to_cache<P: AsRef<std::path::Path>>(&self, path: P) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        let mut writer = std::io::BufWriter::new(file);
        bincode::serialize_into(&mut writer, self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
    }

    pub fn load_from_cache<P: AsRef<std::path::Path>>(path: P) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        let mut reader = std::io::BufReader::new(file);
        bincode::deserialize_from(&mut reader)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
    }

    /// An index cache written before the hash-only list, which held the bundles and files alone.
    pub fn load_from_older_cache<P: AsRef<std::path::Path>>(path: P) -> std::io::Result<Self> {
        let reader = std::io::BufReader::new(std::fs::File::open(path)?);
        let (bundles, files) = bincode::deserialize_from(reader).map_err(std::io::Error::other)?;
        Ok(Self { bundles, files, ..Self::default() })
    }

    fn parse_paths(directories: &[DirectoryInfo], dir_data: &[u8], files: &mut FileMap, hash_algo: HashAlgorithm) {
        if dir_data.is_empty() { return; }

        for d in directories {
            each_path(d, dir_data, |full_path_bytes| {
                let path_str = String::from_utf8_lossy(full_path_bytes).to_string();

                match hash_algo {
                    HashAlgorithm::Murmur64A => {
                         let hash = murmur_hash64a(full_path_bytes);
                         if let Some(f) = files.get_mut(&hash) { 
                             f.path = path_str;
                         }
                    },
                    HashAlgorithm::Fnv1a => {
                         // FNV1a usually expects lowercase in old GGPK? 
                         // LibGGPK3 says: "NameHash(utf8Name) ... utf8Name must be lowercased unless it comes from ggpk before patch 3.21.2"
                         // But wait, older GGPK (FNV) used various casing?
                         // Actually LibGGPK3 code:
                         // case 0x07E47507B4A92E53: return FNV1a64Hash(utf8Name);
                         // AND NameHash(name) calls name.ToLowerInvariant() first if directory hash matches recent Murmur magic.
                         // Wait, if it is FNV (else branch), it allocates stackalloc byte[name.Length] ... NO, it uses original casing?
                         
                         // LibGGPK3 logic:
                         // If root_hash == MURMUR_MAGIC: lower case it, then hash.
                         // Else: use original name to hash?
                         
                         // Let's look at `NameHash(scoped ReadOnlySpan<char> name)` in Index.cs again.
                         /*
                            if (_Directories[0].PathHash == 0xF42A94E69CFF42FEul) { // Murmur
                                name.ToLowerInvariant(span);
                                return MurmurHash64A(...);
                            } else {
                                return NameHash(utf8... original); -> which uses FNV1a64Hash
                            }
                         */
                         
                         // So for FNV, we try original casing?
                         // But my previous code tried all 4 combinations.
                         // Let's try Original first, then Lower?
                         // Optimization: Only compute FNV.
                         
                         let hash = fnv1a64(full_path_bytes);
                         if let Some(f) = files.get_mut(&hash) {
                             f.path = path_str.clone();
                         } else {
                             // Fallback to lower?
                             let lower_bytes = full_path_bytes.to_ascii_lowercase();
                             let hash_lower = fnv1a64(&lower_bytes);
                             if let Some(f) = files.get_mut(&hash_lower) {
                                 f.path = path_str;
                             }
                         }
                    },
                    HashAlgorithm::Unknown => {
                        // Fallback to trying everything (old slow behavior)
                        let lower_bytes = full_path_bytes.to_ascii_lowercase();
                        let hash_murmur = murmur_hash64a(full_path_bytes);
                        let hash_murmur_lower = murmur_hash64a(&lower_bytes);
                        let hash_fnv = fnv1a64(full_path_bytes);
                        let hash_fnv_lower = fnv1a64(&lower_bytes);
                        
                        if let Some(f) = files.get_mut(&hash_murmur) { f.path = path_str; }
                        else if let Some(f) = files.get_mut(&hash_murmur_lower) { f.path = path_str; }
                        else if let Some(f) = files.get_mut(&hash_fnv) { f.path = path_str; }
                        else if let Some(f) = files.get_mut(&hash_fnv_lower) { f.path = path_str; }
                    }
                }
            });
        }
    }
}

/// Calls `found` with each file path one directory's data spells out: names built on the prefixes given before them.
fn each_path(directory: &DirectoryInfo, dir_data: &[u8], mut found: impl FnMut(&[u8])) {
    let start = directory.offset as usize;
    let Some(chunk) = start.checked_add(directory.size as usize).and_then(|end| dir_data.get(start..end)) else { return };
    let mut ptr = 0;
    let mut prefixes: Vec<Vec<u8>> = Vec::new();
    let mut base = false;
    let mut path = Vec::new();
    while ptr + 4 <= chunk.len() {
        let val = LittleEndian::read_u32(&chunk[ptr..ptr + 4]) as usize;
        ptr += 4;
        if val == 0 {
            base = !base;
            if base {
                prefixes.clear();
            }
            continue;
        }
        let rest = &chunk[ptr..];
        let (name, used) = match memchr::memchr(0, rest) {
            Some(end) => (&rest[..end], end + 1),
            None => (&rest[..0], rest.len()),
        };
        ptr += used;
        path.clear();
        if let Some(prefix) = prefixes.get(val - 1) {
            path.extend_from_slice(prefix);
        }
        path.extend_from_slice(name);
        if base {
            prefixes.push(path.clone());
        } else {
            found(&path);
        }
    }
}

pub fn murmur_hash64a(key: &[u8]) -> u64 {
    let seed: u64 = 0x1337B33F;
    let m: u64 = 0xc6a4a7935bd1e995;
    let r: i32 = 47;

    let len = key.len();
    let mut h: u64 = seed ^ ((len as u64).wrapping_mul(m));

    let n_blocks = len / 8;
    let mut data = key;

    for _ in 0..n_blocks {
        let mut k = LittleEndian::read_u64(&data[0..8]);

        k = k.wrapping_mul(m);
        k ^= k >> r;
        k = k.wrapping_mul(m);

        h ^= k;
        h = h.wrapping_mul(m);

        data = &data[8..];
    }

    let remaining = &data;
    if !remaining.is_empty() {
        // C++:
        // switch (len & 7) {
        // case 7: h ^= uint64_t(data2[6]) << 48;
        // case 6: h ^= uint64_t(data2[5]) << 40;
        // ...
        // case 1: h ^= uint64_t(data2[0]);
        //         h *= m;
        // };

        let len_rem = len & 7;
        if len_rem >= 7 { h ^= (remaining[6] as u64) << 48; }
        if len_rem >= 6 { h ^= (remaining[5] as u64) << 40; }
        if len_rem >= 5 { h ^= (remaining[4] as u64) << 32; }
        if len_rem >= 4 { h ^= (remaining[3] as u64) << 24; }
        if len_rem >= 3 { h ^= (remaining[2] as u64) << 16; }
        if len_rem >= 2 { h ^= (remaining[1] as u64) << 8; }
        if len_rem >= 1 { 
            h ^= remaining[0] as u64; 
            h = h.wrapping_mul(m);
        }
    }

    h ^= h >> r;
    h = h.wrapping_mul(m);
    h ^= h >> r;

    h
}

pub fn fnv1a64(key: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in key {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}


fn read_bundle_list<R: Read>(reader: &mut R) -> io::Result<Vec<BundleInfo>> {
    let count = read_i32(reader)?;
    let mut bundles = Vec::with_capacity(count.max(0) as usize);
    for _ in 0..count {
        let mut name = vec![0u8; read_i32(reader)?.max(0) as usize];
        reader.read_exact(&mut name)?;
        let uncompressed_size = read_u32(reader)?;
        bundles.push(BundleInfo { name: String::from_utf8_lossy(&name).to_string(), uncompressed_size });
    }
    Ok(bundles)
}

/// Bytes of one file's entry: its path's hash, then its bundle, offset and size.
const FILE_ENTRY: usize = 20;

fn read_file_entry(entry: &[u8; FILE_ENTRY]) -> FileInfo {
    let field = |at: usize| LittleEndian::read_u32(&entry[at..at + 4]);
    FileInfo { path_hash: LittleEndian::read_u64(&entry[..8]), bundle_index: field(8), file_offset: field(12), file_size: field(16), path: String::new() }
}

fn read_file_list<R: Read>(reader: &mut R) -> io::Result<FileMap> {
    let count = read_i32(reader)?.max(0) as usize;
    let mut files = FileMap::with_capacity_and_hasher(count, Default::default());
    let mut entry = [0u8; FILE_ENTRY];
    for _ in 0..count {
        reader.read_exact(&mut entry)?;
        let file = read_file_entry(&entry);
        files.insert(file.path_hash, file);
    }
    Ok(files)
}

/// A streamed-texture index is stored as a bundle and holds only the bundle and file lists, with no paths.
fn read_streamed_index(stored: &[u8]) -> io::Result<(Vec<BundleInfo>, FileMap)> {
    let mut cursor = Cursor::new(stored);
    let data = crate::bundles::bundle::Bundle::read_header(&mut cursor)?.decompress(&mut cursor)?;
    let mut cursor = Cursor::new(&data[..]);
    Ok((read_bundle_list(&mut cursor)?, read_file_list(&mut cursor)?))
}

fn read_i32<R: Read>(reader: &mut R) -> io::Result<i32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf)?;
    Ok(LittleEndian::read_i32(&buf))
}

fn read_u32<R: Read>(reader: &mut R) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf)?;
    Ok(LittleEndian::read_u32(&buf))
}

fn read_u64<R: Read>(reader: &mut R) -> io::Result<u64> {
    let mut buf = [0u8; 8];
    reader.read_exact(&mut buf)?;
    Ok(LittleEndian::read_u64(&buf))
}




/// `shadercache*/xx/<hash>` blobs: two thirds of the PoE 2 index and never useful to browse.
pub fn is_shader_cache_path(path: &str) -> bool {
    path.get(..11).map(|p| p.eq_ignore_ascii_case("shadercache")).unwrap_or(false)
}

impl Index {
    /// Removes shader-cache entries, the Vulkan ones still found by their path; returns how many were dropped.
    pub fn drop_shader_cache(&mut self) -> usize {
        let before = self.files.len();
        let vulkan = |path: &str| path.get(..18).is_some_and(|p| p.eq_ignore_ascii_case("shadercachevulkan/"));
        let hidden = self
            .files
            .extract_if(|_, f| is_shader_cache_path(&f.path))
            .filter(|(_, f)| vulkan(&f.path))
            .map(|(_, f)| FileInfo { path_hash: murmur_hash64a(f.path.to_ascii_lowercase().as_bytes()), path: String::new(), ..f });
        self.hidden.extend(hidden);
        self.hidden.sort_unstable_by_key(|f| f.path_hash);
        self.hidden.shrink_to_fit();
        self.files.shrink_to_fit();
        before - self.files.len()
    }

    /// A file this index does not list, by `murmur_hash64a` of its lowercase path.
    pub fn unlisted(&self, hash: u64) -> Option<&FileInfo> {
        self.unnamed.get(&hash).or_else(|| self.hidden.binary_search_by_key(&hash, |f| f.path_hash).ok().map(|i| &self.hidden[i]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, bundle_index: u32) -> FileInfo {
        let path_hash = murmur_hash64a(path.to_ascii_lowercase().as_bytes());
        FileInfo { path_hash, bundle_index, file_offset: 7, file_size: 9, path: path.to_string() }
    }

    #[test]
    fn a_hidden_shader_is_found_only_by_its_path() {
        let shader = file("shadercachevulkan/59/592693b16c834d6e57d7bc21f68fdbb4", 0);
        let mut index = Index { files: [(shader.path_hash, shader.clone())].into_iter().collect(), ..Index::default() };
        assert_eq!(index.drop_shader_cache(), 1);
        assert!(index.files.is_empty());
        let found = crate::bundles::extract::find_file_info_by_path(&index, "ShaderCacheVulkan/59/592693b16c834d6e57d7bc21f68fdbb4").expect("the hidden shader");
        assert_eq!((found.file_offset, found.path.as_str()), (shader.file_offset, ""));
    }

    #[test]
    fn a_truncated_file_list_is_an_error() {
        let mut data = 0i32.to_le_bytes().to_vec();
        data.extend(2i32.to_le_bytes());
        data.extend([0u8; FILE_ENTRY]);
        assert_eq!(Index::read(&data).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    fn directory_data() -> (Vec<DirectoryInfo>, Vec<u8>) {
        let mut data = Vec::new();
        let name = |data: &mut Vec<u8>, prefix: u32, text: &str| {
            data.extend(prefix.to_le_bytes());
            data.extend(text.as_bytes());
            data.push(0);
        };
        data.extend(0u32.to_le_bytes());
        name(&mut data, 1, "art/");
        name(&mut data, 1, "models/");
        data.extend(0u32.to_le_bytes());
        name(&mut data, 1, "a.dds");
        name(&mut data, 2, "b.sm");
        let first = data.len() as u32;
        name(&mut data, 1, "shadercachevulkan/59/ab");
        name(&mut data, 1, "shadercached3d11/59/cd");
        let directory = |offset, size| DirectoryInfo { path_hash: 0, offset, size, recursive_size: size };
        (vec![directory(0, first), directory(first, data.len() as u32 - first)], data)
    }

    #[test]
    fn files_are_named_from_the_directories_and_shaders_left_out_when_asked() {
        let (directories, data) = directory_data();
        let paths = ["art/a.dds", "art/models/b.sm", "shadercachevulkan/59/ab", "shadercached3d11/59/cd"];
        let mut entries = Vec::new();
        for (i, key) in paths.iter().map(|p| murmur_hash64a(p.as_bytes())).chain([77]).enumerate() {
            entries.extend(key.to_le_bytes());
            [i as u32, 0, 1].iter().for_each(|field| entries.extend(field.to_le_bytes()));
        }
        let mut all = Index::default();
        all.name_files(&entries, &directories, &data, false);
        for (i, path) in paths.iter().enumerate() {
            let file = &all.files[&murmur_hash64a(path.as_bytes())];
            assert_eq!((file.path.as_str(), file.bundle_index), (*path, i as u32));
        }
        assert_eq!(all.files[&77].path, "", "a file no directory names is kept");

        let mut without = Index::default();
        without.name_files(&entries, &directories, &data, true);
        all.drop_shader_cache();
        let listed = |index: &Index| {
            let mut files: Vec<_> = index.files.iter().map(|(key, f)| (*key, f.path.clone(), f.bundle_index)).collect();
            files.sort();
            (files, index.hidden.iter().map(|f| (f.path_hash, f.bundle_index)).collect::<Vec<_>>())
        };
        assert_eq!(listed(&without), listed(&all));
        assert_eq!((without.files.len(), without.hidden.len()), (3, 1));
    }

    #[test]
    fn streamed_textures_take_their_stubs_names() {
        let stub = file("art/a_colour.dds.header", 0);
        let other = file("art/b.txt", 0);
        let mut index = Index {
            bundles: vec![BundleInfo { name: "Tiny.V0".to_string(), uncompressed_size: 1 }],
            files: [(stub.path_hash, stub), (other.path_hash, other)].into_iter().collect(),
            ..Index::default()
        };
        let full = file("art/a_colour.dds", 1);
        let unnamed = file("art/minimap.dds", 0);
        let streamed = [(full.path_hash, FileInfo { path: String::new(), ..full.clone() }), (unnamed.path_hash, unnamed.clone())].into_iter().collect();
        let bundles = ["HighQ/a", "HighQ/b"].map(|name| BundleInfo { name: name.to_string(), uncompressed_size: 1 }).to_vec();

        assert_eq!(index.name_streamed_textures(bundles, streamed), 1);
        let added = &index.files[&full.path_hash];
        assert_eq!((added.path.as_str(), added.bundle_index, added.file_offset, added.file_size), ("art/a_colour.dds", 2, 7, 9));
        assert_eq!(index.bundles[added.bundle_index as usize].name, "HighQ/b");
        assert!(!index.files.contains_key(&unnamed.path_hash));
        let kept = &index.unnamed[&unnamed.path_hash];
        assert_eq!((kept.path.as_str(), kept.bundle_index), ("", 1));
        assert!(!index.unnamed.contains_key(&full.path_hash));
    }
}
