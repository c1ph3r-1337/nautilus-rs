use compact_str::CompactString;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FolderKind {
    Normal,
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Public,
    Templates,
    Videos,
    Locked,
    Git,
}

impl FolderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Home => "home",
            Self::Desktop => "desktop",
            Self::Documents => "documents",
            Self::Downloads => "downloads",
            Self::Music => "music",
            Self::Pictures => "pictures",
            Self::Public => "public",
            Self::Templates => "templates",
            Self::Videos => "videos",
            Self::Locked => "locked",
            Self::Git => "git",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "home" => Self::Home,
            "desktop" => Self::Desktop,
            "documents" => Self::Documents,
            "downloads" => Self::Downloads,
            "music" => Self::Music,
            "pictures" => Self::Pictures,
            "public" => Self::Public,
            "templates" => Self::Templates,
            "videos" => Self::Videos,
            "locked" => Self::Locked,
            "git" => Self::Git,
            _ => Self::Normal,
        }
    }
}

pub fn folder_asset_path(kind: FolderKind, color: u32) -> CompactString {
    compact_str::format_compact!("folder/{}/{color:06x}.svg", kind.as_str())
}

/// Generates a fixed-geometry rounded folder SVG dynamically colored to match the active palette.
pub fn render_folder_svg(kind: FolderKind, primary_rgb: u32) -> String {
    let front = format!("#{primary_rgb:06x}");
    let back = format!("#{:06x}", darken_rgb(primary_rgb, 0.14));

    let glyph = match kind {
        FolderKind::Normal => "",
        FolderKind::Home => {
            r##"<path d="M32 28.5 23.5 35.8H26V44h4.2v-5h3.6v5H38v-8.2h2.5L32 28.5z" fill="#ffffff" opacity="0.92"/>"##
        }
        FolderKind::Desktop => {
            r##"<rect x="23" y="29" width="18" height="12.5" rx="2" fill="none" stroke="#ffffff" stroke-width="2" opacity="0.92"/><path d="M27.5 44h9" stroke="#ffffff" stroke-width="2" stroke-linecap="round" opacity="0.92"/>"##
        }
        FolderKind::Documents => {
            r##"<path d="M26 28.5h8.5L39 33v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 25 44V30a1.5 1.5 0 0 1 1.5-1.5z" fill="#ffffff" opacity="0.92"/><path d="M28 36h8M28 39.5h8M28 43h5" stroke="__FRONT__" stroke-width="1.5" stroke-linecap="round"/>"##
        }
        FolderKind::Downloads => {
            r##"<path d="M32 28.5v9.5m0 0-3.8-3.8M32 38l3.8-3.8M25 43h14" fill="none" stroke="#ffffff" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" opacity="0.95"/>"##
        }
        FolderKind::Music => {
            r##"<path d="M29.5 41.5V31l8.5-2v9.5" fill="none" stroke="#ffffff" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" opacity="0.92"/><circle cx="27.2" cy="42" r="2.6" fill="#ffffff" opacity="0.92"/><circle cx="35.7" cy="39.8" r="2.6" fill="#ffffff" opacity="0.92"/>"##
        }
        FolderKind::Pictures => {
            r##"<rect x="23.5" y="29.5" width="17" height="13.5" rx="2.2" fill="none" stroke="#ffffff" stroke-width="2" opacity="0.92"/><circle cx="28" cy="34" r="1.5" fill="#ffffff" opacity="0.92"/><path d="M24.5 41.5l4.2-4.2 3.2 2.8 3.2-3.6 4.4 5z" fill="#ffffff" opacity="0.92"/>"##
        }
        FolderKind::Public => {
            r##"<circle cx="32" cy="33" r="3" fill="#ffffff" opacity="0.92"/><path d="M26 43c0-3 2.7-5 6-5s6 2 6 5" fill="#ffffff" opacity="0.92"/>"##
        }
        FolderKind::Templates => {
            r##"<path d="M25.5 29h13v15h-13z" fill="none" stroke="#ffffff" stroke-width="1.9" stroke-dasharray="2.5 2" rx="1.5" opacity="0.92"/>"##
        }
        FolderKind::Videos => {
            r##"<rect x="23.5" y="30" width="17" height="12.5" rx="2.2" fill="none" stroke="#ffffff" stroke-width="2" opacity="0.92"/><path d="M30 33.5l5.5 2.8-5.5 2.8z" fill="#ffffff" opacity="0.92"/>"##
        }
        FolderKind::Locked => {
            r##"<rect x="25.5" y="34.5" width="13" height="9.5" rx="2" fill="#ffffff" opacity="0.94"/><path d="M28.2 34.5v-2.6a3.8 3.8 0 0 1 7.6 0v2.6" fill="none" stroke="#ffffff" stroke-width="2.1" stroke-linecap="round" opacity="0.94"/><circle cx="32" cy="39.2" r="1.4" fill="__FRONT__"/>"##
        }
        FolderKind::Git => {
            r##"<circle cx="27.5" cy="30.5" r="2.2" fill="#ffffff" opacity="0.93"/><circle cx="27.5" cy="42.5" r="2.2" fill="#ffffff" opacity="0.93"/><circle cx="36.5" cy="34.5" r="2.2" fill="#ffffff" opacity="0.93"/><path d="M27.5 32.7v7.6M27.5 39.5c0-3 9-1.5 9-3.2" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" opacity="0.93"/>"##
        }
    };

    let glyph = glyph.replace("__FRONT__", &front);

    format!(
        r##"<svg width="64" height="64" viewBox="0 0 64 64" xmlns="http://www.w3.org/2000/svg">
  <defs>
    <linearGradient id="foldShade" x1="46" y1="40" x2="62" y2="56" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#000000" stop-opacity="0.22"/>
      <stop offset="1" stop-color="#000000" stop-opacity="0"/>
    </linearGradient>
  </defs>
  <path d="M27.002 8.984 13.002 8.988c-1.11 0-1.493 1.013-2.002 1.998V11h-1c-2.216 0-4 1.784-4 4v28c0 2.216 1.784 4 4 4h44c2.216 0 4-1.784 4-4V15c0-2.216-1.784-4-4-4H37.141c-.047-.003-.092-.014-.14-.014h-7.997c-.586-.94-.89-2.002-2.002-2.002z" fill="{back}"/>
  <rect x="9" y="14" width="46" height="19" rx="2" fill="#ffffff" opacity="0.92"/>
  <rect x="14" y="10" width="12" height="2" rx="1" fill="#000000" opacity="0.22"/>
  <path d="M34 16l-3 4H6c-2.216 0-4 1.784-4 4v28c0 2.216 1.784 4 4 4h52c2.216 0 4-1.784 4-4V20c0-2.216-1.784-4-4-4z" fill="{front}"/>
  <path d="M62 40 46 56h12c2.216 0 4-1.784 4-4V40z" fill="url(#foldShade)"/>
  {glyph}
</svg>"##
    )
}

fn darken_rgb(color: u32, amount: f32) -> u32 {
    let k = (1.0 - amount).clamp(0.0, 1.0);
    let r = (((color >> 16) & 0xff) as f32 * k).round() as u32;
    let g = (((color >> 8) & 0xff) as f32 * k).round() as u32;
    let b = ((color & 0xff) as f32 * k).round() as u32;
    ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_palette_folder_svgs() {
        let svg = render_folder_svg(FolderKind::Locked, 0x5bb9d6);
        assert!(svg.contains("#5bb9d6"));
        assert!(svg.contains("<svg"));
    }
}
