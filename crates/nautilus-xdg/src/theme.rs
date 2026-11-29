use compact_str::CompactString;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct ThemePalette {
    pub window_bg: u32,
    pub window_fg: u32,
    pub sidebar_bg: u32,
    pub sidebar_fg: u32,
    pub headerbar_bg: u32,
    pub headerbar_fg: u32,
    pub card_bg: u32,
    pub popover_bg: u32,
    pub accent: u32,
    pub accent_fg: u32,
    pub destructive: u32,
    pub warning: u32,
    pub success: u32,
    pub sidebar_active: u32,
    pub hover_bg: u32,
    pub border_subtle: u32,
    pub muted_fg: u32,
    pub folder_color: u32,
    pub icon_theme: CompactString,
    pub font_family: CompactString,
    pub font_size: f32,
    pub prefer_dark: bool,
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self {
            window_bg: 0x141c1f,
            window_fg: 0xdde2e3,
            sidebar_bg: 0x192326,
            sidebar_fg: 0xdde2e3,
            headerbar_bg: 0x192326,
            headerbar_fg: 0xdde2e3,
            card_bg: 0x1d292d,
            popover_bg: 0x1d292d,
            accent: 0x5bb9d6,
            accent_fg: 0x0e0f10,
            destructive: 0xee6c81,
            warning: 0xf0ae7e,
            success: 0x78e28a,
            sidebar_active: 0x2d383c,
            hover_bg: 0x222f34,
            border_subtle: 0x0f1517,
            muted_fg: 0x8fa0a6,
            folder_color: 0x5bb9d6,
            icon_theme: CompactString::const_new("Tela-circle-blue"),
            font_family: CompactString::const_new("SF Pro Rounded"),
            font_size: 13.0,
            prefer_dark: true,
        }
    }
}

impl ThemePalette {
    pub fn load_from_xdg() -> Self {
        let mut palette = Self::default();
        let config_dir = xdg_config_dir();
        if let Some(ref cfg) = config_dir {
            let gtk4_dir = cfg.join("gtk-4.0");
            let settings_path = gtk4_dir.join("settings.ini");
            if let Ok(ini) = fs::read_to_string(&settings_path) {
                palette.apply_settings_ini(&ini);
            }
            let css_path = gtk4_dir.join("gtk.css");
            if let Ok(css) = fs::read_to_string(&css_path) {
                palette.apply_gtk_css(&css);
            }
        }
        palette
    }

    pub fn gtk4_css_path() -> Option<PathBuf> {
        xdg_config_dir().map(|c| c.join("gtk-4.0/gtk.css"))
    }

    pub fn apply_settings_ini(&mut self, ini: &str) {
        for line in ini.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim();
                let val = v.trim();
                match key {
                    "gtk-icon-theme-name" if !val.is_empty() => {
                        self.icon_theme = CompactString::from(val);
                    }
                    "gtk-font-name" if !val.is_empty() => {
                        let (family, size) = parse_gtk_font_name(val);
                        if !family.is_empty() {
                            self.font_family = CompactString::from(family);
                        }
                        if let Some(pt) = size {
                            self.font_size = (pt * 1.333).clamp(11.0, 20.0);
                        }
                    }
                    "gtk-application-prefer-dark-theme" => {
                        self.prefer_dark = val == "1" || val.eq_ignore_ascii_case("true");
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn apply_gtk_css(&mut self, css: &str) {
        let mut raw_tokens: HashMap<String, String> = HashMap::new();
        for line in css.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("@define-color ") {
                let rest = rest.trim_end_matches(';').trim();
                if let Some((name, val)) = rest.split_once(char::is_whitespace) {
                    raw_tokens.insert(name.trim().to_string(), val.trim().to_string());
                }
            }
        }

        let resolve = |key: &str| -> Option<u32> {
            let mut cur = raw_tokens.get(key)?.as_str();
            for _ in 0..8 {
                if let Some(next_key) = cur.strip_prefix('@') {
                    cur = raw_tokens.get(next_key.trim())?.as_str();
                } else {
                    return parse_hex_rgb(cur);
                }
            }
            None
        };

        if let Some(c) = resolve("window_bg_color") {
            self.window_bg = c;
        }
        if let Some(c) = resolve("window_fg_color") {
            self.window_fg = c;
        }
        if let Some(c) = resolve("sidebar_bg_color") {
            self.sidebar_bg = c;
        }
        if let Some(c) = resolve("sidebar_fg_color") {
            self.sidebar_fg = c;
        }
        if let Some(c) = resolve("headerbar_bg_color") {
            self.headerbar_bg = c;
        }
        if let Some(c) = resolve("headerbar_fg_color") {
            self.headerbar_fg = c;
        }
        if let Some(c) = resolve("card_bg_color") {
            self.card_bg = c;
        }
        if let Some(c) = resolve("popover_bg_color") {
            self.popover_bg = c;
        }
        if let Some(c) = resolve("accent_color").or_else(|| resolve("accent_bg_color")) {
            self.accent = c;
            self.folder_color = c;
        }
        if let Some(c) = resolve("accent_fg_color") {
            self.accent_fg = c;
        }
        if let Some(c) = resolve("destructive_bg_color").or_else(|| resolve("error_bg_color")) {
            self.destructive = c;
        }
        if let Some(c) = resolve("warning_bg_color") {
            self.warning = c;
        }
        if let Some(c) = resolve("success_bg_color") {
            self.success = c;
        }

        // Derive clean active/hover/border tones relative to sidebar & window surfaces
        self.sidebar_active = blend_rgb(self.sidebar_bg, self.window_fg, 0.10);
        self.hover_bg = blend_rgb(self.window_bg, self.window_fg, 0.06);
        self.border_subtle = blend_rgb(self.window_bg, 0x000000, 0.35);
        self.muted_fg = blend_rgb(self.window_fg, self.window_bg, 0.38);
    }
}

pub fn xdg_config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
}

pub fn xdg_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
}

fn parse_gtk_font_name(val: &str) -> (&str, Option<f32>) {
    let mut parts = val.rsplitn(2, ' ');
    let last = parts.next().unwrap_or("");
    if let Ok(size) = last.parse::<f32>() {
        let family = parts.next().unwrap_or("").trim();
        (family, Some(size))
    } else {
        (val.trim(), None)
    }
}

fn parse_hex_rgb(s: &str) -> Option<u32> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() == 6 {
        u32::from_str_radix(hex, 16).ok()
    } else if hex.len() == 8 {
        u32::from_str_radix(&hex[..6], 16).ok()
    } else {
        None
    }
}

pub fn blend_rgb(base: u32, top: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let br = ((base >> 16) & 0xff) as f32;
    let bg = ((base >> 8) & 0xff) as f32;
    let bb = (base & 0xff) as f32;
    let tr = ((top >> 16) & 0xff) as f32;
    let tg = ((top >> 8) & 0xff) as f32;
    let tb = (top & 0xff) as f32;
    let r = (br * inv + tr * a).round() as u32;
    let g = (bg * inv + tg * a).round() as u32;
    let b = (bb * inv + tb * a).round() as u32;
    ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gtk4_css_colors_and_aliases() {
        let css = r#"
            @define-color window_bg_color #141c1f;
            @define-color headerbar_backdrop_color @window_bg_color;
            @define-color accent_color #5bb9d6;
            @define-color sidebar_bg_color #192326;
        "#;
        let mut p = ThemePalette::default();
        p.apply_gtk_css(css);
        assert_eq!(p.window_bg, 0x141c1f);
        assert_eq!(p.accent, 0x5bb9d6);
        assert_eq!(p.sidebar_bg, 0x192326);
    }

    #[test]
    fn loads_local_user_gtk4_theme_if_present() {
        let p = ThemePalette::load_from_xdg();
        assert!(!p.icon_theme.is_empty());
    }
}
