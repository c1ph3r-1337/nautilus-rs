use compact_str::CompactString;
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub fn detect_mime(path: &Path, is_dir: bool) -> CompactString {
    if is_dir {
        return CompactString::const_new("inode/directory");
    }

    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        let by_ext = match lower.as_str() {
            "png" => Some("image/png"),
            "jpg" | "jpeg" => Some("image/jpeg"),
            "webp" => Some("image/webp"),
            "gif" => Some("image/gif"),
            "svg" => Some("image/svg+xml"),
            "bmp" => Some("image/bmp"),
            "pdf" => Some("application/pdf"),
            "zip" => Some("application/zip"),
            "gz" | "tgz" => Some("application/gzip"),
            "xz" | "txz" => Some("application/x-xz"),
            "zst" | "tzst" => Some("application/zstd"),
            "tar" => Some("application/x-tar"),
            "md" | "markdown" => Some("text/markdown"),
            "txt" | "log" | "gnmap" | "nmap" | "conf" | "ini" | "service" => Some("text/plain"),
            "json" => Some("application/json"),
            "toml" => Some("application/toml"),
            "yaml" | "yml" => Some("application/yaml"),
            "xml" => Some("application/xml"),
            "html" | "htm" => Some("text/html"),
            "css" => Some("text/css"),
            "rs" => Some("text/rust"),
            "py" => Some("text/x-python"),
            "sh" | "bash" | "zsh" => Some("application/x-shellscript"),
            "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            "doc" => Some("application/msword"),
            "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            "pptx" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
            "otf" => Some("font/otf"),
            "ttf" => Some("font/ttf"),
            "woff" => Some("font/woff"),
            "woff2" => Some("font/woff2"),
            "mp4" => Some("video/mp4"),
            "mkv" => Some("video/x-matroska"),
            "webm" => Some("video/webm"),
            "mp3" => Some("audio/mpeg"),
            "flac" => Some("audio/flac"),
            "ogg" => Some("audio/ogg"),
            "wav" => Some("audio/wav"),
            _ => None,
        };
        if let Some(m) = by_ext {
            return CompactString::from(m);
        }
    }

    // Pure-Rust magic-bytes inspection for extensionless binaries/documents
    if let Ok(mut f) = File::open(path) {
        let mut buf = [0u8; 512];
        if let Ok(n) = f.read(&mut buf) {
            if n >= 4 && &buf[..4] == b"\x7fELF" {
                return CompactString::const_new("application/x-executable");
            }
            if let Some(kind) = infer::get(&buf[..n]) {
                return CompactString::from(kind.mime_type());
            }
            if std::str::from_utf8(&buf[..n]).is_ok() {
                return CompactString::const_new("text/plain");
            }
        }
    }

    CompactString::const_new("application/octet-stream")
}
