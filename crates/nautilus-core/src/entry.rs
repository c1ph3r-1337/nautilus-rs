use bitflags::bitflags;
use compact_str::CompactString;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct EntryFlags: u16 {
        const IS_DIR         = 1 << 0;
        const IS_SYMLINK     = 1 << 1;
        const IS_BROKEN_LINK = 1 << 2;
        const IS_HIDDEN      = 1 << 3;
        const IS_EXECUTABLE  = 1 << 4;
        const IS_READONLY    = 1 << 5;
        const IS_STARRED     = 1 << 6;
        const IS_LOCKED      = 1 << 7;
        const IS_GIT_REPO    = 1 << 8;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum MimeCategory {
    Folder = 0,
    Image = 1,
    Video = 2,
    Audio = 3,
    Archive = 4,
    Pdf = 5,
    Document = 6,
    Spreadsheet = 7,
    Presentation = 8,
    Code = 9,
    Font = 10,
    Executable = 11,
    Text = 12,
    Unknown = 13,
}

impl MimeCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Image => "Image",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Archive => "Archive",
            Self::Pdf => "PDF Document",
            Self::Document => "Document",
            Self::Spreadsheet => "Spreadsheet",
            Self::Presentation => "Presentation",
            Self::Code => "Source Code",
            Self::Font => "Font",
            Self::Executable => "Executable",
            Self::Text => "Plain Text",
            Self::Unknown => "Unknown",
        }
    }

    pub fn from_extension(ext: &str) -> Self {
        let lower = ext.to_ascii_lowercase();
        match lower.as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif" | "tiff"
            | "tif" | "heic" | "jxl" => Self::Image,
            "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "wmv" | "m4v" => Self::Video,
            "mp3" | "flac" | "ogg" | "opus" | "wav" | "aac" | "m4a" | "wma" => Self::Audio,
            "zip" | "tar" | "gz" | "tgz" | "xz" | "txz" | "zst" | "tzst" | "bz2" | "tbz2"
            | "7z" | "rar" | "deb" | "rpm" | "pkg" => Self::Archive,
            "pdf" => Self::Pdf,
            "doc" | "docx" | "odt" | "rtf" => Self::Document,
            "xls" | "xlsx" | "ods" | "csv" | "tsv" => Self::Spreadsheet,
            "ppt" | "pptx" | "odp" => Self::Presentation,
            "ttf" | "otf" | "woff" | "woff2" => Self::Font,
            "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "go"
            | "java" | "kt" | "rb" | "php" | "sh" | "bash" | "zsh" | "fish" | "lua"
            | "html" | "css" | "scss" | "json" | "toml" | "yaml" | "yml" | "xml" | "sql"
            | "nix" | "zig" | "qml" => Self::Code,
            "md" | "txt" | "log" | "conf" | "ini" | "cfg" | "rst" | "org" | "gnmap" | "nmap"
            | "service" => Self::Text,
            "out" | "bin" | "elf" | "so" | "exe" | "appimage" => Self::Executable,
            _ => Self::Unknown,
        }
    }
}

/// Compact per-entry representation (~88 bytes) to keep 100k-file directories under ~10 MiB.
#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: CompactString,
    pub mime_type: Option<CompactString>,
    pub size: u64,
    pub modified_secs: i64,
    pub created_secs: i64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub flags: EntryFlags,
    pub category: MimeCategory,
    /// Present for virtual views (Recent / Search / Trash) or symlink targets.
    pub full_path_override: Option<Box<PathBuf>>,
    pub symlink_target: Option<Box<PathBuf>>,
    pub trash_id: Option<CompactString>,
}

impl FileEntry {
    #[inline]
    pub fn is_dir(&self) -> bool {
        self.flags.contains(EntryFlags::IS_DIR)
    }

    #[inline]
    pub fn is_hidden(&self) -> bool {
        self.flags.contains(EntryFlags::IS_HIDDEN)
    }

    #[inline]
    pub fn is_symlink(&self) -> bool {
        self.flags.contains(EntryFlags::IS_SYMLINK)
    }

    #[inline]
    pub fn is_readonly(&self) -> bool {
        self.flags.contains(EntryFlags::IS_READONLY)
    }

    #[inline]
    pub fn is_executable(&self) -> bool {
        self.flags.contains(EntryFlags::IS_EXECUTABLE)
    }

    #[inline]
    pub fn is_starred(&self) -> bool {
        self.flags.contains(EntryFlags::IS_STARRED)
    }

    #[inline]
    pub fn is_locked(&self) -> bool {
        self.flags.contains(EntryFlags::IS_LOCKED)
    }

    #[inline]
    pub fn is_git_repo(&self) -> bool {
        self.flags.contains(EntryFlags::IS_GIT_REPO)
    }

    #[inline]
    pub fn extension(&self) -> Option<&str> {
        if self.is_dir() {
            return None;
        }
        let name = self.name.as_str();
        let dot = name.rfind('.')?;
        if dot == 0 || dot + 1 >= name.len() {
            None
        } else {
            Some(&name[dot + 1..])
        }
    }

    pub fn resolve_path(&self, parent_dir: &Path) -> PathBuf {
        if let Some(ref p) = self.full_path_override {
            p.as_ref().clone()
        } else {
            parent_dir.join(self.name.as_str())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Size,
    Modified,
    Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortSpec {
    pub column: SortColumn,
    pub ascending: bool,
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            column: SortColumn::Name,
            ascending: true,
            folders_first: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DirSnapshot {
    pub dir: Arc<PathBuf>,
    pub entries: Vec<FileEntry>,
    pub total_bytes: u64,
    pub dir_count: usize,
    pub file_count: usize,
}

impl DirSnapshot {
    pub fn empty(dir: PathBuf) -> Self {
        Self {
            dir: Arc::new(dir),
            entries: Vec::new(),
            total_bytes: 0,
            dir_count: 0,
            file_count: 0,
        }
    }

    pub fn sorted_indices(&self, sort: SortSpec, show_hidden: bool) -> Vec<usize> {
        let mut indices: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| show_hidden || !e.is_hidden())
            .map(|(i, _)| i)
            .collect();

        indices.sort_unstable_by(|&ia, &ib| {
            let a = &self.entries[ia];
            let b = &self.entries[ib];

            if sort.folders_first {
                match (a.is_dir(), b.is_dir()) {
                    (true, false) => return Ordering::Less,
                    (false, true) => return Ordering::Greater,
                    _ => {}
                }
            }

            let ord = match sort.column {
                SortColumn::Name => nat_cmp(a.name.as_str(), b.name.as_str()),
                SortColumn::Size => a
                    .size
                    .cmp(&b.size)
                    .then_with(|| nat_cmp(a.name.as_str(), b.name.as_str())),
                SortColumn::Modified => a
                    .modified_secs
                    .cmp(&b.modified_secs)
                    .then_with(|| nat_cmp(a.name.as_str(), b.name.as_str())),
                SortColumn::Type => a
                    .category
                    .cmp(&b.category)
                    .then_with(|| nat_cmp(a.name.as_str(), b.name.as_str())),
            };

            if sort.ascending { ord } else { ord.reverse() }
        });

        indices
    }
}

/// Zero-allocation natural alphanumeric comparison matching Nautilus sorting.
pub fn nat_cmp(a: &str, b: &str) -> Ordering {
    let mut ab = a.as_bytes();
    let mut bb = b.as_bytes();

    while !ab.is_empty() && !bb.is_empty() {
        let a_digit = ab[0].is_ascii_digit();
        let b_digit = bb[0].is_ascii_digit();

        if a_digit && b_digit {
            let (na, ra) = take_digits(ab);
            let (nb, rb) = take_digits(bb);
            let ord = cmp_numeric_slices(na, nb);
            if ord != Ordering::Equal {
                return ord;
            }
            ab = ra;
            bb = rb;
        } else if a_digit != b_digit {
            return ab[0].cmp(&bb[0]);
        } else {
            let (sa, ra) = take_non_digits(ab);
            let (sb, rb) = take_non_digits(bb);
            let ord = sa.cmp(sb);
            if ord != Ordering::Equal {
                return ord;
            }
            ab = ra;
            bb = rb;
        }
    }

    ab.len()
        .cmp(&bb.len())
        .then_with(|| a.cmp(b))
}

#[inline]
fn take_digits(bytes: &[u8]) -> (&[u8], &[u8]) {
    let i = bytes
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(bytes.len());
    (&bytes[..i], &bytes[i..])
}

#[inline]
fn take_non_digits(bytes: &[u8]) -> (&[u8], &[u8]) {
    let i = bytes
        .iter()
        .position(|b| b.is_ascii_digit())
        .unwrap_or(bytes.len());
    (&bytes[..i], &bytes[i..])
}

#[inline]
fn cmp_numeric_slices(a: &[u8], b: &[u8]) -> Ordering {
    let a_trim = a.iter().position(|&c| c != b'0').map_or(&[][..], |i| &a[i..]);
    let b_trim = b.iter().position(|&c| c != b'0').map_or(&[][..], |i| &b[i..]);
    a_trim
        .len()
        .cmp(&b_trim.len())
        .then_with(|| a_trim.cmp(b_trim))
        .then_with(|| b.len().cmp(&a.len()))
}

pub fn format_bytes(bytes: u64) -> CompactString {
    const UNITS: [&str; 5] = ["bytes", "kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return compact_str::format_compact!("{bytes} bytes");
    }
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1000.0 && idx + 1 < UNITS.len() {
        val /= 1000.0;
        idx += 1;
    }
    if val >= 100.0 {
        compact_str::format_compact!("{:.0} {}", val, UNITS[idx])
    } else {
        compact_str::format_compact!("{:.1} {}", val, UNITS[idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sorting_orders_numbers_humanly() {
        let mut names = ["backups", "file10.txt", "file2.txt", "file1.txt", "Videos", "AI-VAPT"];
        names.sort_by(|a, b| nat_cmp(a, b));
        assert_eq!(
            names,
            ["AI-VAPT", "Videos", "backups", "file1.txt", "file2.txt", "file10.txt"]
        );
    }

    #[test]
    fn entry_size_stays_compact() {
        assert!(std::mem::size_of::<FileEntry>() <= 128);
    }
}
