use crate::mime::detect_mime;
use crate::theme::{xdg_config_dir, xdg_data_home};
use anyhow::Result;
use compact_str::CompactString;
use std::collections::HashMap;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub struct DesktopApp {
    pub desktop_id: CompactString,
    pub name: CompactString,
    pub exec: String,
    pub icon: Option<CompactString>,
    pub mime_types: Vec<CompactString>,
    pub terminal: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DesktopRegistry {
    apps: Vec<DesktopApp>,
    by_id: HashMap<CompactString, usize>,
    by_mime: HashMap<CompactString, Vec<usize>>,
    default_apps: HashMap<CompactString, CompactString>,
}

impl DesktopRegistry {
    pub fn load() -> Self {
        let mut reg = Self::default();
        let mut dirs = Vec::new();
        if let Some(data_home) = xdg_data_home() {
            dirs.push(data_home.join("applications"));
        }
        if let Some(xdg_data_dirs) = std::env::var_os("XDG_DATA_DIRS") {
            for base in std::env::split_paths(&xdg_data_dirs) {
                let apps = base.join("applications");
                if !dirs.contains(&apps) {
                    dirs.push(apps);
                }
            }
        }
        for fallback in ["/usr/local/share/applications", "/usr/share/applications"] {
            let p = PathBuf::from(fallback);
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }

        for dir in dirs {
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("desktop") {
                    continue;
                }
                let Some(id) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if reg.by_id.contains_key(id) {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(&path)
                    && let Some(app) = parse_desktop_file(id, &content)
                {
                    let idx = reg.apps.len();
                    reg.by_id.insert(app.desktop_id.clone(), idx);
                    for mime in &app.mime_types {
                        reg.by_mime.entry(mime.clone()).or_default().push(idx);
                    }
                    reg.apps.push(app);
                }
            }
        }

        reg.load_mimeapps();
        reg
    }

    pub fn apps_for_path(&self, path: &Path, is_dir: bool) -> Vec<&DesktopApp> {
        let mime = detect_mime(path, is_dir);
        let mut out = Vec::new();
        let mut seen = Vec::new();

        if let Some(default_id) = self.default_apps.get(&mime)
            && let Some(&idx) = self.by_id.get(default_id)
        {
            seen.push(idx);
            out.push(&self.apps[idx]);
        }

        if let Some(indices) = self.by_mime.get(&mime) {
            for &idx in indices {
                if !seen.contains(&idx) {
                    seen.push(idx);
                    out.push(&self.apps[idx]);
                }
            }
        }

        // Generic text fallback
        if mime.starts_with("text/")
            && mime != "text/plain"
            && let Some(indices) = self.by_mime.get("text/plain")
        {
            for &idx in indices {
                if !seen.contains(&idx) {
                    seen.push(idx);
                    out.push(&self.apps[idx]);
                }
            }
        }

        out
    }

    fn load_mimeapps(&mut self) {
        let mut candidates = Vec::new();
        if let Some(cfg) = xdg_config_dir() {
            candidates.push(cfg.join("mimeapps.list"));
        }
        if let Some(data_home) = xdg_data_home() {
            candidates.push(data_home.join("applications/mimeapps.list"));
        }
        candidates.push(PathBuf::from("/usr/share/applications/mimeapps.list"));

        for path in candidates {
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let mut in_default = false;
            for line in content.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_default = line == "[Default Applications]";
                    continue;
                }
                if !in_default || line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((mime, apps)) = line.split_once('=')
                    && let Some(first) = apps.split(';').find(|s| !s.trim().is_empty())
                {
                    self.default_apps
                        .entry(CompactString::from(mime.trim()))
                        .or_insert_with(|| CompactString::from(first.trim()));
                }
            }
        }
    }
}

fn parse_desktop_file(desktop_id: &str, content: &str) -> Option<DesktopApp> {
    let mut in_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut exec = String::new();
    let mut icon = None;
    let mut mime_types = Vec::new();
    let mut no_display = false;
    let mut hidden = false;
    let mut terminal = false;

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "Type" => entry_type = val.to_string(),
            "Name" => name = val.to_string(),
            "Exec" => exec = val.to_string(),
            "Icon" => icon = Some(CompactString::from(val)),
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            "Terminal" => terminal = val.eq_ignore_ascii_case("true"),
            "MimeType" => {
                for m in val.split(';') {
                    let m = m.trim();
                    if !m.is_empty() {
                        mime_types.push(CompactString::from(m));
                    }
                }
            }
            _ => {}
        }
    }

    if entry_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }

    Some(DesktopApp {
        desktop_id: CompactString::from(desktop_id),
        name: CompactString::from(name),
        exec,
        icon,
        mime_types,
        terminal,
    })
}

pub fn launch_with_app(app: &DesktopApp, paths: &[PathBuf]) -> Result<()> {
    let tokens = split_exec_tokens(&app.exec);
    let mut args = Vec::new();
    let mut inserted_files = false;

    for tok in tokens {
        match tok.as_str() {
            "%f" | "%u" => {
                if let Some(first) = paths.first() {
                    args.push(first.to_string_lossy().into_owned());
                    inserted_files = true;
                }
            }
            "%F" | "%U" => {
                for p in paths {
                    args.push(p.to_string_lossy().into_owned());
                }
                inserted_files = true;
            }
            "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            other => args.push(other.to_string()),
        }
    }

    if !inserted_files {
        for p in paths {
            args.push(p.to_string_lossy().into_owned());
        }
    }

    let Some((bin, rest)) = args.split_first() else {
        anyhow::bail!("Empty Exec command");
    };

    let mut cmd = if app.terminal {
        let term = find_terminal_command()
            .ok_or_else(|| anyhow::anyhow!("No supported terminal emulator found in PATH"))?;
        let mut c = Command::new(&term[0]);
        c.args(&term[1..]);
        c.arg("-e").arg(bin).args(rest);
        c
    } else {
        let mut c = Command::new(bin);
        c.args(rest);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    cmd.spawn()?;
    Ok(())
}

fn find_terminal_command() -> Option<Vec<String>> {
    let mut candidates: Vec<Vec<String>> = Vec::new();
    if let Ok(env_term) = std::env::var("TERMINAL")
        && !env_term.trim().is_empty()
    {
        let parts = split_exec_tokens(&env_term);
        if !parts.is_empty() {
            candidates.push(parts);
        }
    }
    for term in [
        "kitty",
        "alacritty",
        "ghostty",
        "foot",
        "wezterm",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "xterm",
    ] {
        candidates.push(vec![term.to_string()]);
    }
    candidates
        .into_iter()
        .find(|parts| find_in_path(&parts[0]))
}

pub fn open_default(path: &Path) -> Result<()> {
    let mut cmd = Command::new("xdg-open");
    cmd.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    cmd.spawn()?;
    Ok(())
}

pub fn open_in_terminal(target: &Path) -> Result<()> {
    let dir = if target.is_file() {
        target.parent().unwrap_or_else(|| Path::new("/"))
    } else if target.is_dir() {
        target
    } else {
        target.parent().unwrap_or_else(|| Path::new("/"))
    };

    if let Some(parts) = find_terminal_command() {
        let mut cmd = Command::new(&parts[0]);
        cmd.args(&parts[1..]);
        if parts[0].ends_with("wezterm") {
            cmd.args(["start", "--cwd"]).arg(dir);
        } else {
            cmd.current_dir(dir);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        if cmd.spawn().is_ok() {
            return Ok(());
        }
    }
    anyhow::bail!("No supported terminal emulator found in PATH")
}

fn find_in_path(bin: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let is_exec = |p: &Path| {
        fs::metadata(p)
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
            .unwrap_or(false)
    };
    if bin.contains('/') {
        return is_exec(Path::new(bin));
    }
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| is_exec(&dir.join(bin)))
}

fn split_exec_tokens(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in exec.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
