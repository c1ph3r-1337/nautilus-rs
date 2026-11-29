use anyhow::Result;
use gpui::{AssetSource, SharedString};
use nautilus_xdg::{FolderKind, IconIndex, IconStyle, render_folder_svg};
use parking_lot::RwLock;
use std::borrow::Cow;
use std::fs;
use std::sync::Arc;

pub struct XdgIconAssets {
    index: Arc<RwLock<IconIndex>>,
}

impl XdgIconAssets {
    pub fn new(index: Arc<RwLock<IconIndex>>) -> Self {
        Self { index }
    }

    pub fn update_index(&self, new_index: IconIndex) {
        *self.index.write() = new_index;
    }
}

impl AssetSource for XdgIconAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(rest) = path.strip_prefix("folder/") {
            let trimmed = rest.strip_suffix(".svg").unwrap_or(rest);
            if let Some((kind_str, hex_str)) = trimmed.split_once('/')
                && let Ok(color) = u32::from_str_radix(hex_str, 16)
            {
                let svg = render_folder_svg(FolderKind::parse(kind_str), color);
                return Ok(Some(Cow::Owned(svg.into_bytes())));
            }
            return Ok(None);
        }

        if let Some(name) = path.strip_prefix("symbolic/") {
            let clean = name.strip_suffix(".svg").unwrap_or(name);
            let idx = self.index.read();
            if let Some(file_path) = idx.resolve(clean, IconStyle::Symbolic)
                && let Ok(bytes) = fs::read(file_path)
            {
                return Ok(Some(Cow::Owned(bytes)));
            }
            if let Some(svg) = builtin_symbolic_svg(clean) {
                return Ok(Some(Cow::Borrowed(svg.as_bytes())));
            }
            return Ok(None);
        }

        if let Some(name) = path.strip_prefix("theme/") {
            let clean = name.strip_suffix(".svg").unwrap_or(name);
            let idx = self.index.read();
            if let Some(file_path) = idx.resolve(clean, IconStyle::Color)
                && let Ok(bytes) = fs::read(file_path)
            {
                return Ok(Some(Cow::Owned(bytes)));
            }
            return Ok(None);
        }

        if let Some(svg) = builtin_symbolic_svg(path.strip_suffix(".svg").unwrap_or(path)) {
            return Ok(Some(Cow::Borrowed(svg.as_bytes())));
        }

        Ok(None)
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

fn builtin_symbolic_svg(name: &str) -> Option<&'static str> {
    let svg = match name {
        "system-search-symbolic" | "edit-find-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M6.5 1a5.5 5.5 0 1 0 3.47 9.77l3.63 3.63a.75.75 0 1 0 1.06-1.06l-3.63-3.63A5.5 5.5 0 0 0 6.5 1zm0 1.5a4 4 0 1 1 0 8 4 4 0 0 1 0-8z"/></svg>"#,
        "open-menu-symbolic" | "view-more-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><circle fill="currentColor" cx="8" cy="3" r="1.4"/><circle fill="currentColor" cx="8" cy="8" r="1.4"/><circle fill="currentColor" cx="8" cy="13" r="1.4"/></svg>"#,
        "go-previous-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M10.5 2.5 5 8l5.5 5.5-1.06 1.06L2.88 8l6.56-6.56z"/></svg>"#,
        "go-next-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M5.5 2.5 11 8l-5.5 5.5 1.06 1.06L13.12 8 6.56 1.44z"/></svg>"#,
        "pan-down-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="m4 6 4 4 4-4z"/></svg>"#,
        "view-grid-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M2 2h5v5H2V2zm7 0h5v5H9V2zM2 9h5v5H2V9zm7 0h5v5H9V9z"/></svg>"#,
        "view-list-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M2 3h2v2H2V3zm4 0h8v2H6V3zM2 7h2v2H2V7zm4 0h8v2H6V7zm-4 4h2v2H2v-2zm4 0h8v2H6v-2z"/></svg>"#,
        "folder-new-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M2 3a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1H8L6.5 3H2zm7 4h2v2h2v1.5h-2v2H9v-2H7V9h2V7z"/></svg>"#,
        "user-home-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M8 1.5 1.5 7.5H3v6.5h4v-4h2v4h4V7.5h1.5L8 1.5z"/></svg>"#,
        "document-open-recent-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zm0 1.5a5 5 0 1 1 0 10 5 5 0 0 1 0-10zm-.5 2v3.5l2.5 1.5.75-1.2-1.75-1.05V5H7.5z"/></svg>"#,
        "starred-symbolic" | "non-starred-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="m8 1.3 2.1 4.3 4.7.7-3.4 3.3.8 4.7L8 12l-4.2 2.3.8-4.7-3.4-3.3 4.7-.7L8 1.3z"/></svg>"#,
        "network-workgroup-symbolic" | "network-server-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M2 2h12v5H2V2zm1.5 1.5v2h2v-2h-2zM2 9h12v5H2V9zm1.5 1.5v2h2v-2h-2z"/></svg>"#,
        "user-trash-symbolic" | "user-trash-full-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M6 1.5V3H2.5v1.5h11V3H10V1.5H6zM3.5 5.5l.8 8.5h7.4l.8-8.5h-9z"/></svg>"#,
        "folder-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M1.5 3A1.5 1.5 0 0 1 3 1.5h3.5L8 3h5A1.5 1.5 0 0 1 14.5 4.5v8A1.5 1.5 0 0 1 13 14H3a1.5 1.5 0 0 1-1.5-1.5V3z"/></svg>"#,
        "drive-harddisk-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M3 2a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h10a1 1 0 0 0 1-1V3a1 1 0 0 0-1-1H3zm1 8.5h8V12H4v-1.5z"/></svg>"#,
        "media-eject-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="m8 3.5-5 6h10l-5-6zM3 11.5h10V13H3v-1.5z"/></svg>"#,
        "changes-prevent-symbolic" | "system-lock-screen-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M8 2a3 3 0 0 0-3 3v2H4a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V8a1 1 0 0 0-1-1h-1V5a3 3 0 0 0-3-3zm-1.5 3a1.5 1.5 0 1 1 3 0v2h-3V5z"/></svg>"#,
        "emblem-symbolic-link-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M6 3h7v7l-2.2-2.2-4.6 4.6-1.6-1.6 4.6-4.6L6 3z"/></svg>"#,
        "window-close-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="m4.3 3.3 3.7 3.7 3.7-3.7 1 1L9 8l3.7 3.7-1 1L8 9l-3.7 3.7-1-1L7 8 3.3 4.3z"/></svg>"#,
        "tab-new-symbolic" | "list-add-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M7.25 2v5.25H2v1.5h5.25V14h1.5V8.75H14v-1.5H8.75V2h-1.5z"/></svg>"#,
        "document-edit-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M11.8 1.6a1.5 1.5 0 0 1 2.1 0l.5.5a1.5 1.5 0 0 1 0 2.1L5.8 12.8l-3.6.9.9-3.6 8.7-8.5z"/></svg>"#,
        "utilities-terminal-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M2 2a1.5 1.5 0 0 0-1.5 1.5v9A1.5 1.5 0 0 0 2 14h12a1.5 1.5 0 0 0 1.5-1.5v-9A1.5 1.5 0 0 0 14 2H2zm1.8 3.2 3.3 2.8-3.3 2.8-.9-1.1L5 8 2.9 6.3l.9-1.1zM8 10.5h4.5V12H8v-1.5z"/></svg>"#,
        "eye-open-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M8 3C4.2 3 1.4 5.7.5 8c.9 2.3 3.7 5 7.5 5s6.6-2.7 7.5-5C14.6 5.7 11.8 3 8 3zm0 8a3 3 0 1 1 0-6 3 3 0 0 1 0 6zm0-4.5A1.5 1.5 0 1 0 8 9.5a1.5 1.5 0 0 0 0-3z"/></svg>"#,
        "eye-closed-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M2.3 1.3 1.3 2.3l2 2C1.9 5.3 1 6.7.5 8c.9 2.3 3.7 5 7.5 5 1.5 0 2.9-.4 4.1-1.1l1.6 1.6 1-1L2.3 1.3zM8 11a3 3 0 0 1-3-3c0-.5.1-.9.3-1.3l3.9 3.9c-.4.2-.8.4-1.2.4zm7.5-3c-.5-1.2-1.5-2.6-2.9-3.6l-1.1 1.1c.9.7 1.7 1.6 2.2 2.5-.6 1.2-1.8 2.5-3.4 3.2l1.1 1.1c1.9-.9 3.4-2.5 4.1-4.3z"/></svg>"#,
        "git-branch-symbolic" => r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><circle cx="4.5" cy="3" r="1.8" fill="currentColor"/><circle cx="4.5" cy="13" r="1.8" fill="currentColor"/><circle cx="11.5" cy="6" r="1.8" fill="currentColor"/><path fill="none" stroke="currentColor" stroke-width="1.6" d="M4.5 4.8v6.4M4.5 10.5c0-2.5 7-1.4 7-2.7"/></svg>"#,
        _ => return None,
    };
    Some(svg)
}
