//! Pictures in the history window, without GTK: which image items still need a thumbnail, a
//! bounded cache of the decoded ones (least recently used goes first), and the decoding itself,
//! which runs off the main thread.

use std::collections::{HashMap, HashSet, VecDeque};

use cy_ffi::{ImageFormat, PasteRepresentation, SupercyEngine};

use crate::image::{self, Rgba};

/// Thumbnails kept decoded: at most 160 × 160 pixels each, so about 12 MB in all.
pub const CACHE_CAPACITY: usize = 120;
/// Longer side of the larger picture of the selected image, in pixels.
pub const PREVIEW_PIXELS: u32 = 360;

/// A bounded cache of decoded thumbnails by item id, and the ids being decoded.
#[derive(Debug)]
pub struct Cache<V> {
    capacity: usize,
    values: HashMap<String, V>,
    /// Ids from least to most recently used.
    order: VecDeque<String>,
    /// Asked for and not back yet.
    pending: HashSet<String>,
    /// Items without a picture, not asked for again (bounded like the values).
    missing: HashSet<String>,
}

impl<V> Cache<V> {
    /// An empty cache holding at most `capacity` values (at least one).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            values: HashMap::new(),
            order: VecDeque::new(),
            pending: HashSet::new(),
            missing: HashSet::new(),
        }
    }

    /// The value for `id`, now the most recently used.
    pub fn get(&mut self, id: &str) -> Option<&V> {
        if !self.values.contains_key(id) {
            return None;
        }
        self.touch(id);
        self.values.get(id)
    }

    /// Of `ids`, those to decode: not cached, not missing and not already asked for. They count
    /// as asked for from now on. At most the capacity, so a long list never evicts what it shows.
    pub fn wanted<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let mut wanted = Vec::new();
        for id in ids {
            if self.pending.len() >= self.capacity {
                break;
            }
            if self.values.contains_key(id)
                || self.missing.contains(id)
                || self.pending.contains(id)
            {
                continue;
            }
            self.pending.insert(id.to_owned());
            wanted.push(id.to_owned());
        }
        wanted
    }

    /// Keeps the decoded value for `id` (or notes that it has none), dropping the least recently
    /// used value when the cache is full.
    pub fn insert(&mut self, id: &str, value: Option<V>) {
        self.pending.remove(id);
        let Some(value) = value else {
            if self.missing.len() >= self.capacity {
                self.missing.clear();
            }
            self.missing.insert(id.to_owned());
            return;
        };
        if self.values.insert(id.to_owned(), value).is_none() {
            self.order.push_back(id.to_owned());
        } else {
            self.touch(id);
        }
        while self.values.len() > self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.values.remove(&oldest);
        }
    }

    /// How many values are kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether no value is kept.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    fn touch(&mut self, id: &str) {
        if let Some(at) = self.order.iter().position(|kept| kept == id) {
            let kept = self.order.remove(at);
            self.order.extend(kept);
        }
    }
}

/// The thumbnail of image item `id`, decoded: the one stored at copy time, otherwise one made
/// from the image (a synced image may come without one); `None` when there is no PNG.
#[must_use]
pub fn thumbnail(engine: &SupercyEngine, id: &str) -> Option<Rgba> {
    if let Some(stored) = engine.thumbnail(id.to_owned()).ok().flatten()
        && let Some(decoded) = image::decode_png(&stored)
    {
        return Some(decoded);
    }
    let png = image_png(engine, id)?;
    let decoded = image::decode_png_within(&png, image::THUMBNAIL_SOURCE_PIXELS)?;
    Some(image::shrink(&decoded, image::THUMBNAIL_PIXELS))
}

/// The selected image item `id` at most `max_pixels` on its longer side, for the preview.
#[must_use]
pub fn preview(engine: &SupercyEngine, id: &str, max_pixels: u32) -> Option<Rgba> {
    let png = image_png(engine, id)?;
    let decoded = image::decode_png_within(&png, image::THUMBNAIL_SOURCE_PIXELS)?;
    Some(image::shrink(&decoded, max_pixels))
}

/// The PNG of image item `id`, if it holds one.
fn image_png(engine: &SupercyEngine, id: &str) -> Option<Vec<u8>> {
    engine.payload(id.to_owned()).ok()?.into_iter().find_map(
        |representation| match representation {
            PasteRepresentation::Image {
                format: ImageFormat::Png,
                bytes,
                ..
            } => Some(bytes),
            _ => None,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::capture::{Content, snapshot};
    use crate::keystore::MemoryKeystore;

    const NOW: u64 = 1_700_000_000_000;

    #[test]
    fn the_least_recently_used_thumbnail_goes_first() {
        let mut cache = Cache::new(2);
        assert_eq!(cache.wanted(["a", "b"]), ["a", "b"]);
        cache.insert("a", Some(1));
        cache.insert("b", Some(2));
        assert_eq!(cache.get("a"), Some(&1), "a is now the most recent");
        assert_eq!(cache.wanted(["c"]), ["c"]);
        cache.insert("c", Some(3));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get("b"), None, "b went");
        assert_eq!(cache.get("a"), Some(&1));
        assert_eq!(cache.get("c"), Some(&3));
    }

    #[test]
    fn nothing_is_asked_for_twice() {
        let mut cache = Cache::new(10);
        assert_eq!(cache.wanted(["a", "b"]), ["a", "b"]);
        assert!(cache.wanted(["a", "b"]).is_empty(), "already asked for");
        cache.insert("a", Some(()));
        cache.insert("b", None);
        assert!(cache.wanted(["a", "b"]).is_empty(), "cached, or has none");
        assert!(cache.get("b").is_none());
        assert_eq!(cache.wanted(["c"]), ["c"]);
    }

    #[test]
    fn a_long_list_asks_for_no_more_than_fits() {
        let mut cache: Cache<u8> = Cache::new(3);
        let ids = ["a", "b", "c", "d", "e"];
        assert_eq!(cache.wanted(ids), ["a", "b", "c"]);
        assert!(cache.wanted(ids).is_empty(), "the others wait");
        cache.insert("a", Some(1));
        assert_eq!(cache.wanted(ids), ["d"]);
        assert!(!cache.is_empty());
    }

    #[test]
    fn replacing_a_value_keeps_one_entry() {
        let mut cache = Cache::new(2);
        cache.insert("a", Some(1));
        cache.insert("a", Some(2));
        cache.insert("b", Some(3));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get("a"), Some(&2));
    }

    #[test]
    fn thumbnails_and_previews_come_from_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let engine = SupercyEngine::open(path, Arc::new(MemoryKeystore::default()), NOW).unwrap();
        let png = image::encode_png(&Rgba {
            width: 800,
            height: 400,
            pixels: vec![120; 800 * 400 * 4],
        })
        .unwrap();
        let targets = vec![("image/png".to_owned(), Content::Data(png))];
        engine.ingest(snapshot(targets, None, NOW)).unwrap();
        let targets = vec![("UTF8_STRING".to_owned(), Content::Data(b"words".to_vec()))];
        engine.ingest(snapshot(targets, None, NOW + 1)).unwrap();
        let items = engine.list(None, 0, 10).unwrap();
        let (text, picture) = (&items[0].id, &items[1].id);

        let small = thumbnail(&engine, picture).unwrap();
        assert_eq!((small.width, small.height), (160, 80));
        let larger = preview(&engine, picture, PREVIEW_PIXELS).unwrap();
        assert_eq!((larger.width, larger.height), (360, 180));
        assert_eq!(thumbnail(&engine, text), None);
        assert_eq!(preview(&engine, text, PREVIEW_PIXELS), None);
        assert_eq!(thumbnail(&engine, "not an id"), None);
    }
}
