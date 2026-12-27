//! Image handles and the texture cache backends share.
//!
//! An [`Image`] holds only where its pixels come from. They are decoded when a
//! backend first needs a texture and freed once it is on the GPU, so a lost or
//! evicted texture is simply decoded again.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Larger images are refused (the WebGPU default texture limit).
pub const MAX_IMAGE_SIDE: u32 = 8192;

pub enum Source {
    /// A PNG, JPEG, ... file in memory, decoded by the platform.
    Encoded(Cow<'static, [u8]>),
    /// Straight-alpha RGBA8 rows produced on demand.
    Pixels { width: u32, height: u32, generate: Box<dyn Fn() -> Vec<u8>> },
}

/// Cheap to clone. Create once and keep it: every new handle is a new texture.
#[derive(Clone)]
pub struct Image {
    id: u32,
    source: Rc<Source>,
}

impl Image {
    fn new(source: Source) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        Image { id: NEXT.fetch_add(1, Ordering::Relaxed), source: Rc::new(source) }
    }

    /// From file contents, e.g. `include_bytes!` or `std::fs::read`.
    pub fn encoded(bytes: impl Into<Cow<'static, [u8]>>) -> Self {
        Self::new(Source::Encoded(bytes.into()))
    }

    /// From pixels computed when needed.
    pub fn rgba(width: u32, height: u32, generate: impl Fn() -> Vec<u8> + 'static) -> Self {
        Self::new(Source::Pixels { width, height, generate: Box::new(generate) })
    }

    /// Never zero.
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn source(&self) -> &Source {
        &self.source
    }
}

struct Entry<T> {
    value: T,
    bytes: u64,
    used: u64,
}

/// GPU textures by image id. What the current scene shows is never evicted;
/// the rest is kept up to a budget, least recently used first out.
pub struct Cache<T> {
    entries: HashMap<u32, Entry<T>>,
    frame: u64,
}

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Cache { entries: HashMap::new(), frame: 0 }
    }
}

impl<T> Cache<T> {
    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// Marks the entry as part of the current scene. `false` if absent.
    pub fn touch(&mut self, id: u32) -> bool {
        match self.entries.get_mut(&id) {
            Some(e) => {
                e.used = self.frame;
                true
            }
            None => false,
        }
    }

    pub fn insert(&mut self, id: u32, value: T, bytes: u64) {
        self.entries.insert(id, Entry { value, bytes, used: self.frame });
    }

    pub fn get(&self, id: u32) -> Option<&T> {
        self.entries.get(&id).map(|e| &e.value)
    }

    pub fn bytes(&self) -> u64 {
        self.entries.values().map(|e| e.bytes).sum()
    }

    /// Drops textures outside the current scene until they total at most
    /// `budget` bytes.
    pub fn evict(&mut self, budget: u64) {
        let mut idle: Vec<(u64, u32, u64)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.used < self.frame)
            .map(|(&id, e)| (e.used, id, e.bytes))
            .collect();
        let mut total: u64 = idle.iter().map(|&(_, _, bytes)| bytes).sum();
        idle.sort_unstable();
        for (_, id, bytes) in idle {
            if total <= budget {
                break;
            }
            self.entries.remove(&id);
            total -= bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eviction_spares_the_scene_and_drops_the_oldest_first() {
        let mut cache = Cache::default();
        for id in 1..=3 {
            cache.begin_frame();
            cache.insert(id, (), 10);
        }
        cache.begin_frame();
        cache.touch(1);
        cache.evict(10);
        assert!(cache.get(1).is_some(), "visible");
        assert!(cache.get(2).is_none(), "oldest idle");
        assert!(cache.get(3).is_some(), "within budget");
        cache.evict(0);
        assert_eq!(cache.bytes(), 10);
    }

    #[test]
    fn handles_are_distinct() {
        let make = || Image::rgba(1, 1, || vec![0; 4]);
        assert_ne!(make().id(), make().id());
        let a = make();
        assert_eq!(a.id(), a.clone().id());
    }
}
