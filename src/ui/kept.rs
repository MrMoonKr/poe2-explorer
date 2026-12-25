//! What the viewers keep of what they have decoded, and when they let it go.

use crate::settings::CacheLimit;
use crate::ui::mesh_preview::{Material, MeshTexture};
use eframe::egui;
use lru::LruCache;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError, Weak};

/// Something kept, by the parts of memory it takes: which each is, and its bytes. Things that share a part name it alike.
pub trait Weighs {
    fn parts(&self) -> Vec<(usize, usize)>;
}

impl Weighs for Arc<Material> {
    fn parts(&self) -> Vec<(usize, usize)> {
        self.textures().map(|texture| (Arc::as_ptr(texture) as usize, texture.bytes())).collect()
    }
}

impl Weighs for Arc<crate::ui::world::mesh_preview::Material> {
    fn parts(&self) -> Vec<(usize, usize)> {
        vec![(Arc::as_ptr(self) as usize, self.bytes())]
    }
}

impl Weighs for egui::TextureHandle {
    fn parts(&self) -> Vec<(usize, usize)> {
        Vec::new()
    }
}

/// The bytes of everything kept, a part that several share counted once.
#[derive(Default)]
struct Weight {
    /// How many share each part, and its bytes.
    parts: HashMap<usize, (usize, usize)>,
    bytes: usize,
}

impl Weight {
    fn add(&mut self, parts: &[(usize, usize)]) {
        for &(part, bytes) in parts {
            let shared = self.parts.entry(part).or_insert((0, bytes));
            if shared.0 == 0 {
                self.bytes += bytes;
            }
            shared.0 += 1;
        }
    }

    fn remove(&mut self, parts: &[(usize, usize)]) {
        for (part, _) in parts {
            let Some(shared) = self.parts.get_mut(part) else { continue };
            shared.0 -= 1;
            if shared.0 == 0 {
                self.bytes -= shared.1;
                self.parts.remove(part);
            }
        }
    }
}

/// How much a `Background` keeps.
#[derive(Clone, Copy)]
pub enum Most {
    Count(usize),
    /// The bytes a cache limit gives, whatever it is set to at the time.
    Bytes(CacheLimit),
}

/// What a worker thread decoded, by path; `None` = it could not be.
pub type Batch<D> = Vec<(String, Option<D>)>;

/// What a worker thread decodes one batch at a time, kept by path (`None` = it could not be decoded). Past the most it
/// keeps, what went longest unasked for goes, but nothing that is in view.
pub struct Background<D, T> {
    pub cache: HashMap<String, Option<T>>,
    order: LruCache<String, ()>,
    weight: Weight,
    /// What the view last asked for, sorted.
    view: Vec<String>,
    pending: HashSet<String>,
    rx: Option<Receiver<Batch<D>>>,
    most: Most,
}

impl<D, T: Weighs> Background<D, T> {
    pub fn new(most: Most) -> Self {
        Self { cache: HashMap::new(), order: LruCache::unbounded(), weight: Weight::default(), view: Vec::new(), pending: HashSet::new(), rx: None, most }
    }

    /// Takes everything the view shows, decoded or not, once a frame. The paths neither decoded nor on their way, and
    /// where to send them once decoded; `None` when there are none or while a batch is out.
    pub fn start(&mut self, mut paths: Vec<String>) -> Option<(Vec<String>, Sender<Batch<D>>)> {
        paths.sort_unstable();
        paths.dedup();
        self.view = paths;
        for path in &self.view {
            self.order.promote(path);
        }
        self.trim();
        if self.rx.is_some() {
            return None;
        }
        let missing: Vec<String> = self.view.iter().filter(|path| !self.cache.contains_key(*path) && !self.pending.contains(*path)).cloned().collect();
        if missing.is_empty() {
            return None;
        }
        self.pending.extend(missing.iter().cloned());
        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        Some((missing, tx))
    }

    pub fn poll(&mut self, ctx: &egui::Context, keep: impl Fn(&str, D) -> T) {
        let Some(rx) = &self.rx else { return };
        // A finished batch raises no input event, so the wait for one has to ask for its own frames.
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        match rx.try_recv() {
            Ok(batch) => {
                self.rx = None;
                for (path, decoded) in batch {
                    self.pending.remove(&path);
                    let kept = decoded.map(|decoded| keep(&path, decoded));
                    self.weight.add(&kept.as_ref().map(Weighs::parts).unwrap_or_default());
                    self.order.put(path.clone(), ());
                    if let Some(Some(before)) = self.cache.insert(path, kept) {
                        self.weight.remove(&before.parts());
                    }
                }
                self.trim();
                ctx.request_repaint();
            }
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.pending.clear();
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn trim(&mut self) {
        while match self.most {
            Most::Count(most) => self.order.len() > most,
            Most::Bytes(limit) => self.weight.bytes > limit.bytes(),
        } {
            // Everything in view was asked for after everything that is not.
            let Some((oldest, ())) = self.order.peek_lru().filter(|(path, _)| self.view.binary_search(path).is_err()) else { break };
            let oldest = oldest.clone();
            self.order.pop(&oldest);
            if let Some(Some(old)) = self.cache.remove(&oldest) {
                self.weight.remove(&old.parts());
            }
        }
    }
}

/// The decoded textures some material still holds, by what was decoded and how, so materials that read the same one share it.
#[derive(Clone, Default)]
pub struct SharedTextures(Arc<Mutex<HashMap<String, Weak<MeshTexture>>>>);

impl SharedTextures {
    pub fn get_or(&self, key: String, decode: impl FnOnce() -> Option<MeshTexture>) -> Option<Arc<MeshTexture>> {
        let held = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = held().get(&key).and_then(Weak::upgrade) {
            return Some(known);
        }
        let texture = Arc::new(decode()?);
        let mut held = held();
        // Another thread may have decoded it meanwhile.
        if let Some(known) = held.get(&key).and_then(Weak::upgrade) {
            return Some(known);
        }
        held.insert(key, Arc::downgrade(&texture));
        Some(texture)
    }

    /// Forgets the textures no material holds any more.
    pub fn sweep(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, texture| texture.strong_count() > 0);
    }
}

/// What the graphics card holds for each material. Past the limit what went longest undrawn goes, but nothing the last
/// pictures drew; and so does what was made for a material nothing holds any more.
pub struct OnCard<T> {
    kept: Vec<Kept<T>>,
    weight: Weight,
    picture: u64,
}

struct Kept<T> {
    /// Weak, so the card's copy does not hold the decoded one in memory.
    material: Weak<Material>,
    parts: Vec<(usize, usize)>,
    drawn: u64,
    value: T,
}

/// Pictures back a material may have been drawn and still be safe: two views can take turns drawing.
const PICTURES_BACK: u64 = 2;

impl<T> Default for OnCard<T> {
    fn default() -> Self {
        Self { kept: Vec::new(), weight: Weight::default(), picture: 0 }
    }
}

impl<T> OnCard<T> {
    /// Before a picture is drawn: lets go of what no longer fits in `most` bytes. Places found before this are not valid after it.
    pub fn next_picture(&mut self, most: usize) {
        self.picture += 1;
        let weight = &mut self.weight;
        self.kept.retain(|kept| {
            let held = kept.material.strong_count() > 0;
            if !held {
                weight.remove(&kept.parts);
            }
            held
        });
        while self.weight.bytes > most {
            let oldest = self.kept.iter().enumerate().min_by_key(|(_, kept)| kept.drawn).filter(|(_, kept)| kept.drawn + PICTURES_BACK < self.picture);
            let Some((at, _)) = oldest else { break };
            let old = self.kept.swap_remove(at);
            self.weight.remove(&old.parts);
        }
    }

    pub fn bytes(&self) -> usize {
        self.weight.bytes
    }

    pub fn place(&self, material: &Arc<Material>) -> Option<usize> {
        self.place_where(material, |_| true)
    }

    /// Where the card's copy of `material` that `which` picks is, if it has one.
    pub fn place_where(&self, material: &Arc<Material>, which: impl Fn(&T) -> bool) -> Option<usize> {
        self.kept.iter().position(|kept| std::ptr::eq(kept.material.as_ptr(), Arc::as_ptr(material)) && which(&kept.value))
    }

    /// Marks what is at `at` as drawn in this picture.
    pub fn draw(&mut self, at: usize) -> &T {
        self.kept[at].drawn = self.picture;
        &self.kept[at].value
    }

    pub fn put(&mut self, material: &Arc<Material>, parts: Vec<(usize, usize)>, value: T) {
        self.weight.add(&parts);
        self.kept.push(Kept { material: Arc::downgrade(material), parts, drawn: self.picture, value });
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.kept.iter().map(|kept| &kept.value)
    }
}

impl<T> std::ops::Index<usize> for OnCard<T> {
    type Output = T;

    fn index(&self, at: usize) -> &T {
        &self.kept[at].value
    }
}

/// Material textures are kept by their bytes.
impl<D, T: Weighs> Default for Background<D, T> {
    fn default() -> Self {
        Self::new(Most::Bytes(CacheLimit::Materials))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part of its own number, as many megabytes.
    impl Weighs for u32 {
        fn parts(&self) -> Vec<(usize, usize)> {
            vec![(*self as usize, (*self as usize) << 20)]
        }
    }

    fn deliver(bg: &mut Background<u32, u32>, ctx: &egui::Context, paths: &[(&str, u32)]) {
        let Some((missing, tx)) = bg.start(paths.iter().map(|(p, _)| p.to_string()).collect()) else { return };
        let size = |path: &str| paths.iter().find(|(p, _)| *p == path).unwrap().1;
        tx.send(missing.into_iter().map(|p| (p.clone(), Some(size(&p)))).collect()).unwrap();
        bg.poll(ctx, |_, d| d);
    }

    fn kept(bg: &Background<u32, u32>) -> Vec<&str> {
        let mut kept: Vec<&str> = bg.cache.keys().map(String::as_str).collect();
        kept.sort_unstable();
        kept
    }

    #[test]
    fn what_is_in_view_stays_past_the_limit_and_the_least_recently_used_goes_first() {
        let ctx = egui::Context::default();
        let mut bg = Background::new(Most::Count(2));
        deliver(&mut bg, &ctx, &[("a", 1), ("b", 1), ("c", 1)]);
        assert_eq!(bg.cache.len(), 3, "a view of three keeps all three");
        deliver(&mut bg, &ctx, &[("a", 1)]);
        deliver(&mut bg, &ctx, &[("a", 1), ("d", 1)]);
        assert_eq!(kept(&bg), ["a", "d"]);
    }

    #[test]
    fn what_is_kept_is_weighed_with_shared_parts_counted_once() {
        let ctx = egui::Context::default();
        let mut bg = Background::new(Most::Bytes(CacheLimit::Materials));
        // 200 megabytes that two share, then 250 more, fit in the 512 there are by default.
        deliver(&mut bg, &ctx, &[("a", 200), ("b", 200)]);
        deliver(&mut bg, &ctx, &[("c", 250)]);
        assert_eq!((kept(&bg), bg.weight.bytes >> 20), (vec!["a", "b", "c"], 450));
        // Letting go of one that shares frees nothing, so both go.
        deliver(&mut bg, &ctx, &[("d", 100)]);
        assert_eq!((kept(&bg), bg.weight.bytes >> 20), (vec!["c", "d"], 350));
        // A view larger than the limit stays whole, with one more to come.
        let large = [("e", 300), ("f", 301), ("g", 302)];
        deliver(&mut bg, &ctx, &large);
        deliver(&mut bg, &ctx, &[large[0], large[1], large[2], ("h", 1)]);
        assert_eq!(kept(&bg), ["e", "f", "g", "h"]);
        deliver(&mut bg, &ctx, &[("h", 1)]);
        assert_eq!(kept(&bg), ["g", "h"], "once it is left, only what fits is kept");
    }

    #[test]
    fn a_worker_that_dies_frees_its_paths_to_be_asked_again() {
        let ctx = egui::Context::default();
        let mut bg: Background<u32, u32> = Background::new(Most::Count(4));
        let (_, tx) = bg.start(vec!["a".to_string()]).unwrap();
        drop(tx);
        bg.poll(&ctx, |_, d| d);
        assert!(bg.rx.is_none() && bg.pending.is_empty());
        assert!(bg.start(vec!["a".to_string()]).is_some());
    }

    fn texture(side: u32) -> MeshTexture {
        MeshTexture::new(&image::RgbaImage::from_pixel(side, side, image::Rgba([255; 4])))
    }

    fn material(colour: Arc<MeshTexture>) -> Arc<Material> {
        Arc::new(Material { colour: Some(colour), surface: None, glow: None, shading: Default::default(), hidden: false })
    }

    #[test]
    fn materials_share_a_texture_read_the_same_way_while_one_holds_it() {
        let shared = SharedTextures::default();
        let first = shared.get_or("a".into(), || Some(texture(4))).unwrap();
        let again = shared.get_or("a".into(), || panic!("decoded twice")).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert!(shared.get_or("b".into(), || None).is_none());
        drop((first, again));
        shared.sweep();
        assert!(shared.0.lock().unwrap().is_empty());
    }

    #[test]
    fn the_card_lets_go_of_what_went_longest_undrawn_and_of_what_nothing_holds() {
        let mut card: OnCard<char> = OnCard::default();
        let mut made: Vec<Arc<Material>> = (0..3).map(|_| material(Arc::new(texture(4)))).collect();
        let each = made[0].parts()[0].1;
        for (material, name) in made.iter().zip(['a', 'b', 'c']) {
            card.put(material, material.parts(), name);
        }
        let left = |card: &OnCard<char>| {
            let mut left: Vec<char> = card.values().copied().collect();
            left.sort_unstable();
            left
        };
        // `b` and `c` are drawn and `a` is not: it goes once it is some pictures back, and they stay past the limit.
        for _ in 0..4 {
            card.next_picture(each);
            for material in &made[1..] {
                let at = card.place(material).unwrap();
                card.draw(at);
            }
        }
        assert_eq!(left(&card), ['b', 'c']);
        assert!(card.place(&made[0]).is_none());
        made.pop();
        card.next_picture(usize::MAX);
        assert_eq!((left(&card), card.weight.bytes), (vec!['b'], each));
    }
}
