use crate::folder_svg::FolderKind;
use crate::places::UserDirs;
use crate::theme::xdg_data_home;
use compact_str::CompactString;
use nautilus_core::{FileEntry, MimeCategory};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconStyle {
    Color,
    Symbolic,
}

#[derive(Clone, Debug)]
pub struct IconIndex {
    theme_name: CompactString,
    color_icons: HashMap<CompactString, PathBuf>,
    symbolic_icons: HashMap<CompactString, PathBuf>,
}

impl IconIndex {
    pub fn build(theme_name: &str) -> Self {
        let mut index = Self {
            theme_name: CompactString::from(theme_name),
            color_icons: HashMap::with_capacity(2048),
            symbolic_icons: HashMap::with_capacity(1024),
        };

        let search_roots = icon_search_roots();
        // Index Adwaita symbolic icons first for crisp rounded Libadwaita sidebar & UI chrome
        for root in &search_roots {
            let adwaita_dir = root.join("Adwaita");
            if adwaita_dir.is_dir() {
                for sub in [
                    "symbolic/places",
                    "symbolic/devices",
                    "symbolic/actions",
                    "symbolic/status",
                    "symbolic/emblems",
                    "symbolic/categories",
                ] {
                    index.scan_icon_dir(&adwaita_dir, sub);
                }
            }
        }

        let mut visited = HashSet::new();
        let mut queue = vec![theme_name.to_string()];

        while let Some(current_theme) = queue.pop() {
            if current_theme.is_empty() || !visited.insert(current_theme.clone()) {
                continue;
            }
            for root in &search_roots {
                let theme_dir = root.join(&current_theme);
                if !theme_dir.is_dir() {
                    continue;
                }
                let index_file = theme_dir.join("index.theme");
                if let Ok(content) = fs::read_to_string(&index_file) {
                    let (dirs, inherits) = parse_index_theme(&content);
                    for dir_rel in dirs {
                        index.scan_icon_dir(&theme_dir, &dir_rel);
                    }
                    for parent in inherits.into_iter().rev() {
                        if !visited.contains(&parent) {
                            queue.push(parent);
                        }
                    }
                } else {
                    index.scan_fallback_subdirs(&theme_dir);
                }
            }
            if !visited.contains("hicolor") && queue.is_empty() {
                queue.push("hicolor".to_string());
            }
        }

        index
    }

    pub fn theme_name(&self) -> &str {
        self.theme_name.as_str()
    }

    pub fn len_color(&self) -> usize {
        self.color_icons.len()
    }

    pub fn len_symbolic(&self) -> usize {
        self.symbolic_icons.len()
    }

    pub fn resolve(&self, name: &str, style: IconStyle) -> Option<&PathBuf> {
        match style {
            IconStyle::Symbolic => {
                if let Some(p) = self.symbolic_icons.get(name) {
                    return Some(p);
                }
                let with_suffix = format!("{name}-symbolic");
                self.symbolic_icons
                    .get(with_suffix.as_str())
                    .or_else(|| self.color_icons.get(name))
            }
            IconStyle::Color => self
                .color_icons
                .get(name)
                .or_else(|| self.symbolic_icons.get(name)),
        }
    }

    pub fn resolve_first(&self, candidates: &[&str], style: IconStyle) -> Option<&PathBuf> {
        for name in candidates {
            if let Some(p) = self.resolve(name, style) {
                return Some(p);
            }
        }
        None
    }

    pub fn folder_kind_for(
        entry: &FileEntry,
        parent_dir: &Path,
        user_dirs: &UserDirs,
    ) -> FolderKind {
        if entry.is_locked() {
            return FolderKind::Locked;
        }
        let full = entry.resolve_path(parent_dir);
        match user_dirs.special_folder_icon(&full) {
            Some("user-home") => return FolderKind::Home,
            Some("user-desktop") => return FolderKind::Desktop,
            Some("folder-documents") => return FolderKind::Documents,
            Some("folder-download") => return FolderKind::Downloads,
            Some("folder-music") => return FolderKind::Music,
            Some("folder-pictures") => return FolderKind::Pictures,
            Some("folder-publicshare") => return FolderKind::Public,
            Some("folder-templates") => return FolderKind::Templates,
            Some("folder-videos") => return FolderKind::Videos,
            _ => {}
        }
        if entry.is_git_repo() {
            FolderKind::Git
        } else {
            FolderKind::Normal
        }
    }

    pub fn resolve_entry_icon(
        &self,
        entry: &FileEntry,
        parent_dir: &Path,
        user_dirs: &UserDirs,
    ) -> Option<&PathBuf> {
        if entry.is_dir() {
            let full = entry.resolve_path(parent_dir);
            let special = user_dirs.special_folder_icon(&full);
            if let Some(icon_name) = special
                && let Some(p) = self.resolve_first(&[icon_name, "folder"], IconStyle::Color)
            {
                return Some(p);
            }
            return self.resolve_first(&["folder", "inode-directory", "blue-folder"], IconStyle::Color);
        }

        let ext = entry.extension().map(|e| e.to_ascii_lowercase());
        if let Some(ref ext) = ext {
            let candidates: &[&str] = match ext.as_str() {
                "md" | "markdown" => &["text-markdown", "text-x-markdown", "text-plain"],
                "docx" | "doc" => &[
                    "application-msword",
                    "application-vnd.openxmlformats-officedocument.wordprocessingml.document",
                    "x-office-document",
                ],
                "xlsx" | "xls" | "csv" => &[
                    "application-msexcel",
                    "application-vnd.ms-excel",
                    "x-office-spreadsheet",
                ],
                "pptx" | "ppt" => &["application-mspowerpoint", "x-office-presentation"],
                "pdf" => &["application-pdf"],
                "py" => &["text-x-python", "application-x-python"],
                "rs" => &["text-rust", "text-x-rust", "text-x-script", "text-plain"],
                "sh" | "bash" | "zsh" => &["application-x-shellscript", "text-x-script"],
                "xml" | "html" | "htm" => &["text-xml", "application-xml", "text-html"],
                "json" => &["application-json", "text-plain"],
                "otf" | "ttf" | "woff" | "woff2" => &[
                    "font-x-generic",
                    "application-x-font-otf",
                    "application-x-font-ttf",
                    "application-font-woff",
                ],
                "xz" | "txz" | "gz" | "tgz" | "zst" | "tar" | "zip" | "7z" | "rar" => &[
                    "application-x-xz-compressed-tar",
                    "application-x-compressed-tar",
                    "application-gzip",
                    "application-archive-zip",
                    "application-archive",
                    "package-x-generic",
                ],
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" => &[
                    "image-x-generic",
                    "application-images",
                ],
                "mp4" | "mkv" | "webm" | "avi" | "mov" => &["video-x-generic"],
                "mp3" | "flac" | "ogg" | "wav" => &["audio-x-generic"],
                "nmap" | "gnmap" | "txt" | "log" | "conf" | "ini" | "out" => {
                    if ext == "out" && entry.is_executable() {
                        &["application-x-executable", "application-octet-stream"]
                    } else {
                        &["text-x-generic", "text-plain"]
                    }
                }
                _ => &[],
            };
            if let Some(p) = self.resolve_first(candidates, IconStyle::Color) {
                return Some(p);
            }
        }

        let fallback: &[&str] = match entry.category {
            MimeCategory::Folder => &["folder", "inode-directory"],
            MimeCategory::Image => &["image-x-generic", "application-images"],
            MimeCategory::Video => &["video-x-generic"],
            MimeCategory::Audio => &["audio-x-generic"],
            MimeCategory::Archive => &["application-archive", "package-x-generic"],
            MimeCategory::Pdf => &["application-pdf"],
            MimeCategory::Document => &["x-office-document", "application-msword"],
            MimeCategory::Spreadsheet => &["x-office-spreadsheet"],
            MimeCategory::Presentation => &["x-office-presentation"],
            MimeCategory::Font => &["font-x-generic", "application-font-woff"],
            MimeCategory::Executable => &["application-x-executable", "application-octet-stream"],
            MimeCategory::Code | MimeCategory::Text => &["text-x-generic", "text-plain"],
            MimeCategory::Unknown => &["text-x-generic", "application-octet-stream"],
        };
        self.resolve_first(fallback, IconStyle::Color)
    }

    fn scan_icon_dir(&mut self, theme_dir: &Path, dir_rel: &str) {
        if dir_rel.contains("@2x") || dir_rel.contains("@3x") {
            return;
        }
        // Memory optimization: skip tiny 16/22/24 bitmap dirs when scalable/symbolic exist
        let is_symbolic_dir = dir_rel.contains("symbolic");
        let is_scalable = dir_rel.starts_with("scalable");
        let is_preferred_size =
            is_scalable || dir_rel.starts_with("64") || dir_rel.starts_with("48");
        if !is_symbolic_dir && !is_preferred_size {
            return;
        }
        let dir = theme_dir.join(dir_rel);
        let Ok(rd) = fs::read_dir(&dir) else {
            return;
        };

        for entry in rd.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
                continue;
            };
            if ext != "svg" && ext != "png" {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let key = CompactString::from(stem);

            if is_symbolic_dir || stem.ends_with("-symbolic") {
                self.symbolic_icons.entry(key).or_insert(path);
            } else if is_preferred_size {
                // Prefer SVG over PNG and scalable over small sizes
                match self.color_icons.get_mut(&key) {
                    Some(existing) => {
                        let existing_svg = existing.extension().and_then(|s| s.to_str()) == Some("svg");
                        if !existing_svg && ext == "svg" {
                            *existing = path;
                        }
                    }
                    None => {
                        self.color_icons.insert(key, path);
                    }
                }
            } else {
                self.color_icons.entry(key).or_insert(path);
            }
        }
    }

    fn scan_fallback_subdirs(&mut self, theme_dir: &Path) {
        for sub in [
            "scalable/places",
            "scalable/mimetypes",
            "scalable/apps",
            "scalable/devices",
            "symbolic/places",
            "symbolic/actions",
            "symbolic/devices",
            "symbolic/status",
            "symbolic/emblems",
            "48x48/places",
            "48x48/mimetypes",
        ] {
            self.scan_icon_dir(theme_dir, sub);
        }
    }
}

fn icon_search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(Path::new(&home).join(".icons"));
    }
    if let Some(data_home) = xdg_data_home() {
        roots.push(data_home.join("icons"));
    }
    roots.push(PathBuf::from("/usr/local/share/icons"));
    roots.push(PathBuf::from("/usr/share/icons"));
    roots
}

fn parse_index_theme(content: &str) -> (Vec<String>, Vec<String>) {
    let mut dirs = Vec::new();
    let mut inherits = Vec::new();
    let mut in_header = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            in_header = trimmed == "[Icon Theme]";
            continue;
        }
        if !in_header {
            continue;
        }
        if let Some(val) = trimmed.strip_prefix("Directories=") {
            dirs = val
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        } else if let Some(val) = trimmed.strip_prefix("Inherits=") {
            inherits = val
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }

    // Prioritize scalable and symbolic directories first
    dirs.sort_by_key(|d| {
        if d.starts_with("scalable/") {
            0u8
        } else if d.starts_with("symbolic/") {
            1
        } else if d.starts_with("64") || d.starts_with("48") {
            2
        } else if d.starts_with("32") || d.starts_with("24") || d.starts_with("22") {
            3
        } else {
            4
        }
    });

    (dirs, inherits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_tela_circle_blue_icons() {
        let index = IconIndex::build("Tela-circle-blue");
        assert!(index.resolve("folder", IconStyle::Color).is_some());
        assert!(
            index
                .resolve("user-home-symbolic", IconStyle::Symbolic)
                .is_some()
        );
    }
}
