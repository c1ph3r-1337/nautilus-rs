use gpui::RenderImage;
use image::imageops::FilterType;
use image::{Frame, RgbaImage};
use lru::LruCache;
use md5::{Digest, Md5};
use parking_lot::Mutex;
use smallvec::SmallVec;
use std::collections::HashSet;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const DEFAULT_MAX_BYTES: usize = 64 * 1024 * 1024;
const THUMB_DIM: u32 = 128;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    pub path: PathBuf,
    pub modified_secs: i64,
}

struct CachedThumb {
    image: Arc<RenderImage>,
    byte_len: usize,
}

struct Inner {
    cache: LruCache<ThumbKey, CachedThumb>,
    in_flight: HashSet<ThumbKey>,
    current_bytes: usize,
    max_bytes: usize,
}

#[derive(Clone)]
pub struct ThumbnailManager {
    inner: Arc<Mutex<Inner>>,
    generation: Arc<AtomicU64>,
    disk_cache_dir: Option<PathBuf>,
    ready_tx: async_channel::Sender<ThumbKey>,
    pub ready_rx: async_channel::Receiver<ThumbKey>,
}

impl ThumbnailManager {
    pub fn new(max_bytes: usize) -> Self {
        let (ready_tx, ready_rx) = async_channel::unbounded();
        let disk_cache_dir = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .map(|c| c.join("thumbnails/normal"));

        Self {
            inner: Arc::new(Mutex::new(Inner {
                cache: LruCache::new(NonZeroUsize::new(4096).unwrap()),
                in_flight: HashSet::new(),
                current_bytes: 0,
                max_bytes: max_bytes.max(1024 * 1024),
            })),
            generation: Arc::new(AtomicU64::new(1)),
            disk_cache_dir,
            ready_tx,
            ready_rx,
        }
    }

    pub fn default_bounded() -> Self {
        Self::new(DEFAULT_MAX_BYTES)
    }

    pub fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn current_bytes(&self) -> usize {
        self.inner.lock().current_bytes
    }

    pub fn is_supported_image(path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            return false;
        };
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico"
        )
    }

    pub fn get_or_request(&self, key: ThumbKey) -> Option<Arc<RenderImage>> {
        if !Self::is_supported_image(&key.path) {
            return None;
        }
        {
            let mut guard = self.inner.lock();
            if let Some(hit) = guard.cache.get(&key) {
                return Some(hit.image.clone());
            }
            if !guard.in_flight.insert(key.clone()) {
                return None;
            }
        }

        let this = self.clone();
        let expected_gen = self.generation.load(Ordering::Relaxed);
        rayon::spawn(move || {
            if this.generation.load(Ordering::Relaxed) != expected_gen {
                this.inner.lock().in_flight.remove(&key);
                return;
            }
            if let Some((img, byte_len)) = this.load_or_generate(&key.path) {
                this.insert_cached(key.clone(), img, byte_len);
                let _ = this.ready_tx.try_send(key);
            } else {
                this.inner.lock().in_flight.remove(&key);
            }
        });

        None
    }

    pub fn insert_cached(&self, key: ThumbKey, image: Arc<RenderImage>, byte_len: usize) {
        let mut guard = self.inner.lock();
        guard.in_flight.remove(&key);
        if let Some(prev) = guard.cache.put(
            key,
            CachedThumb {
                image,
                byte_len,
            },
        ) {
            guard.current_bytes = guard.current_bytes.saturating_sub(prev.byte_len);
        }
        guard.current_bytes = guard.current_bytes.saturating_add(byte_len);

        while guard.current_bytes > guard.max_bytes {
            let Some((_, evicted)) = guard.cache.pop_lru() else {
                break;
            };
            guard.current_bytes = guard.current_bytes.saturating_sub(evicted.byte_len);
        }
    }

    fn load_or_generate(&self, path: &Path) -> Option<(Arc<RenderImage>, usize)> {
        let disk_path = self.disk_cache_path(path);
        if let Some(ref dp) = disk_path
            && let Ok(bytes) = fs::read(dp)
            && let Ok(img) = image::load_from_memory(&bytes)
        {
            return Some(rgba_to_render_image(img.into_rgba8()));
        }

        // Skip huge raw files (> 40 MiB) to keep memory flat
        if let Ok(meta) = fs::metadata(path)
            && meta.len() > 40 * 1024 * 1024
        {
            return None;
        }

        let decoded = image::open(path).ok()?;
        let thumb = decoded.thumbnail(THUMB_DIM, THUMB_DIM).into_rgba8();

        if let Some(ref dp) = disk_path {
            if let Some(parent) = dp.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = thumb.save(dp);
        }

        Some(rgba_to_render_image(thumb))
    }

    fn disk_cache_path(&self, path: &Path) -> Option<PathBuf> {
        let dir = self.disk_cache_dir.as_ref()?;
        let abs = path.canonicalize().ok().unwrap_or_else(|| path.to_path_buf());
        let uri = format!("file://{}", abs.to_string_lossy());
        let mut hasher = Md5::new();
        hasher.update(uri.as_bytes());
        let digest = hasher.finalize();
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        Some(dir.join(format!("{hex}.png")))
    }
}

fn rgba_to_render_image(mut rgba: RgbaImage) -> (Arc<RenderImage>, usize) {
    let byte_len = rgba.as_raw().len();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let render = Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(rgba), 1)));
    (render, byte_len)
}

pub fn decode_and_resize_for_test(rgba: RgbaImage) -> (Arc<RenderImage>, usize) {
    let resized = image::imageops::resize(&rgba, 64, 64, FilterType::Triangle);
    rgba_to_render_image(resized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn enforces_strict_memory_cap() {
        let mgr = ThumbnailManager::new(1024 * 1024); // 1 MiB cap
        for i in 0..200 {
            let buf = RgbaImage::from_pixel(64, 64, Rgba([i as u8, 100, 200, 255]));
            let (img, bytes) = decode_and_resize_for_test(buf);
            mgr.insert_cached(
                ThumbKey {
                    path: PathBuf::from(format!("/tmp/{i}.png")),
                    modified_secs: i,
                },
                img,
                bytes,
            );
        }
        assert!(mgr.current_bytes() <= 1024 * 1024);
    }
}
