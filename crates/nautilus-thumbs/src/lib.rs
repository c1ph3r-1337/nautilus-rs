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

const DEFAULT_MAX_BYTES: usize = 32 * 1024 * 1024;
const THUMB_DIM: u32 = 128;
const MAX_DECODE_ALLOC_BYTES: u64 = 128 * 1024 * 1024;
const MAX_IMAGE_DIM: u32 = 16_384;
const DEFAULT_CACHE_CAPACITY: NonZeroUsize = match NonZeroUsize::new(4096) {
    Some(v) => v,
    None => unreachable!(),
};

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
                cache: LruCache::new(DEFAULT_CACHE_CAPACITY),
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
            if let Some((img, byte_len)) = this.load_or_generate(&key.path, key.modified_secs) {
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

    fn load_or_generate(&self, path: &Path, modified_secs: i64) -> Option<(Arc<RenderImage>, usize)> {
        let uri = file_uri_rfc3986(path);
        let disk_path = self.disk_cache_path(&uri);
        if let Some(ref dp) = disk_path
            && let Ok(bytes) = fs::read(dp)
            && thumbnail_mtime_matches(&bytes, modified_secs)
            && let Ok(img) = decode_bounded_bytes(&bytes)
        {
            return Some(rgba_to_render_image(img.into_rgba8()));
        }

        // Skip huge raw files (> 40 MiB) to keep memory flat
        if let Ok(meta) = fs::metadata(path)
            && meta.len() > 40 * 1024 * 1024
        {
            return None;
        }

        let decoded = decode_bounded_file(path)?;
        let thumb = decoded.thumbnail(THUMB_DIM, THUMB_DIM).into_rgba8();

        if let Some(ref dp) = disk_path {
            if let Some(parent) = dp.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(mut raw_png) = encode_png_with_metadata(&thumb, &uri, modified_secs) {
                let tmp = dp.with_extension("png.tmp");
                if fs::write(&tmp, &mut raw_png).is_ok() {
                    let _ = fs::rename(&tmp, dp);
                }
            }
        }

        Some(rgba_to_render_image(thumb))
    }

    fn disk_cache_path(&self, uri: &str) -> Option<PathBuf> {
        let dir = self.disk_cache_dir.as_ref()?;
        let mut hasher = Md5::new();
        hasher.update(uri.as_bytes());
        let digest = hasher.finalize();
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        Some(dir.join(format!("{hex}.png")))
    }
}

fn file_uri_rfc3986(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut out = String::from("file://");
    for &b in abs.as_os_str().as_bytes() {
        if b == b'/' || b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn decode_bounded_file(path: &Path) -> Option<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM);
    limits.max_image_height = Some(MAX_IMAGE_DIM);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    reader.limits(limits);
    reader.decode().ok()
}

fn decode_bounded_bytes(bytes: &[u8]) -> image::ImageResult<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM);
    limits.max_image_height = Some(MAX_IMAGE_DIM);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()?;
    reader.limits(limits);
    reader.decode()
}

/// Checks Freedesktop `Thumb::MTime` PNG tEXt chunk to invalidate stale cached thumbnails.
fn thumbnail_mtime_matches(png_bytes: &[u8], expected_mtime: i64) -> bool {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if png_bytes.len() < 8 || &png_bytes[..8] != PNG_SIG {
        return false;
    }
    let mut pos = 8;
    while pos + 12 <= png_bytes.len() {
        let len = u32::from_be_bytes([
            png_bytes[pos],
            png_bytes[pos + 1],
            png_bytes[pos + 2],
            png_bytes[pos + 3],
        ]) as usize;
        let kind = &png_bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let Some(data_end) = data_start.checked_add(len) else {
            return false;
        };
        if data_end + 4 > png_bytes.len() {
            return false;
        }
        if kind == b"tEXt"
            && let Some(nul) = png_bytes[data_start..data_end].iter().position(|&b| b == 0)
            && &png_bytes[data_start..data_start + nul] == b"Thumb::MTime"
            && let Ok(val_str) = std::str::from_utf8(&png_bytes[data_start + nul + 1..data_end])
            && let Ok(stored) = val_str.parse::<i64>()
        {
            return stored == expected_mtime;
        }
        if kind == b"IEND" {
            break;
        }
        pos = data_end + 4;
    }
    false
}

/// Encodes PNG and injects Freedesktop `Thumb::URI` and `Thumb::MTime` tEXt chunks.
fn encode_png_with_metadata(img: &RgbaImage, uri: &str, mtime: i64) -> anyhow::Result<Vec<u8>> {
    let mut raw = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut raw), image::ImageFormat::Png)?;
    let mut out = Vec::with_capacity(raw.len() + uri.len() + 96);
    if raw.len() < 33 {
        return Ok(raw);
    }
    // Insert right after signature (8) + IHDR chunk (25) = 33 bytes
    out.extend_from_slice(&raw[..33]);
    write_text_chunk(&mut out, b"Thumb::URI", uri.as_bytes());
    write_text_chunk(&mut out, b"Thumb::MTime", mtime.to_string().as_bytes());
    out.extend_from_slice(&raw[33..]);
    Ok(out)
}

fn write_text_chunk(out: &mut Vec<u8>, key: &[u8], val: &[u8]) {
    let mut data = Vec::with_capacity(key.len() + 1 + val.len());
    data.extend_from_slice(key);
    data.push(0);
    data.extend_from_slice(val);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(b"tEXt");
    out.extend_from_slice(&data);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in b"tEXt".iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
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

    #[test]
    fn embeds_and_validates_freedesktop_thumb_metadata() {
        let img = RgbaImage::from_pixel(16, 16, Rgba([10, 20, 30, 255]));
        let uri = file_uri_rfc3986(Path::new("/tmp/my photo #1.png"));
        assert!(uri.contains("%20") && uri.contains("%23"));
        let png = encode_png_with_metadata(&img, &uri, 123456789).unwrap();
        assert!(thumbnail_mtime_matches(&png, 123456789));
        assert!(!thumbnail_mtime_matches(&png, 999999999));
    }
}
