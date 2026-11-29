use compact_str::CompactString;
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct GitRepoInfo {
    pub branch: CompactString,
    pub is_detached: bool,
    pub head_sha: CompactString,
    pub last_commit_msg: CompactString,
    pub last_commit_author: CompactString,
    pub remote_url: Option<CompactString>,
    pub tracked_files: usize,
    pub local_branches: Vec<CompactString>,
}

#[inline]
pub fn is_git_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

pub fn inspect_git_repo(dir: &Path) -> Option<GitRepoInfo> {
    let dot_git = find_dot_git(dir)?;
    let git_dir = if dot_git.is_file() {
        let content = fs::read_to_string(&dot_git).ok()?;
        let rel = content.trim().strip_prefix("gitdir:")?.trim();
        let p = Path::new(rel);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            dot_git.parent()?.join(p)
        }
    } else {
        dot_git
    };

    let head_raw = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head_trim = head_raw.trim();

    let (branch, is_detached, mut head_sha) = if let Some(ref_path) = head_trim.strip_prefix("ref: ") {
        let ref_trim = ref_path.trim();
        let branch_name = ref_trim
            .strip_prefix("refs/heads/")
            .unwrap_or(ref_trim);
        let sha = resolve_ref(&git_dir, ref_trim).unwrap_or_default();
        (CompactString::from(branch_name), false, sha)
    } else {
        let short = &head_trim[..head_trim.len().min(7)];
        (
            CompactString::from(format!("detached@{short}")),
            true,
            CompactString::from(head_trim),
        )
    };

    if head_sha.len() > 7 {
        head_sha.truncate(7);
    }

    let (last_commit_author, last_commit_msg) = parse_last_head_log(&git_dir);
    let remote_url = parse_origin_url(&git_dir);
    let tracked_files = read_index_entry_count(&git_dir).unwrap_or(0);
    let local_branches = collect_branches(&git_dir);

    Some(GitRepoInfo {
        branch,
        is_detached,
        head_sha,
        last_commit_msg,
        last_commit_author,
        remote_url,
        tracked_files,
        local_branches,
    })
}

fn find_dot_git(start: &Path) -> Option<std::path::PathBuf> {
    let mut cur = Some(start);
    while let Some(d) = cur {
        let candidate = d.join(".git");
        if candidate.exists() {
            return Some(candidate);
        }
        cur = d.parent();
    }
    None
}

fn resolve_ref(git_dir: &Path, ref_name: &str) -> Option<CompactString> {
    let direct = git_dir.join(ref_name);
    if let Ok(s) = fs::read_to_string(direct) {
        return Some(CompactString::from(s.trim()));
    }
    if let Ok(packed) = fs::read_to_string(git_dir.join("packed-refs")) {
        for line in packed.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            if let Some((sha, r)) = line.split_once(' ')
                && r.trim() == ref_name
            {
                return Some(CompactString::from(sha.trim()));
            }
        }
    }
    None
}

fn parse_last_head_log(git_dir: &Path) -> (CompactString, CompactString) {
    let Ok(raw) = fs::read_to_string(git_dir.join("logs/HEAD")) else {
        return (CompactString::default(), CompactString::default());
    };
    let Some(last) = raw.lines().rfind(|l| !l.trim().is_empty()) else {
        return (CompactString::default(), CompactString::default());
    };
    let (meta, msg) = match last.split_once('\t') {
        Some((m, msg)) => (m, msg.trim()),
        None => (last, ""),
    };
    // Extract author before `<email>`
    let author = meta
        .split_once('<')
        .map(|(prefix, _)| {
            prefix
                .split_whitespace()
                .skip(2)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let clean_msg = msg
        .strip_prefix("commit: ")
        .or_else(|| msg.strip_prefix("commit (initial): "))
        .unwrap_or(msg);

    (CompactString::from(author), CompactString::from(clean_msg))
}

fn parse_origin_url(git_dir: &Path) -> Option<CompactString> {
    let raw = fs::read_to_string(git_dir.join("config")).ok()?;
    let mut in_origin = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_origin = t == r#"[remote "origin"]"#;
            continue;
        }
        if in_origin && let Some(rest) = t.strip_prefix("url") {
            let rest = rest.trim_start();
            if let Some(val) = rest.strip_prefix('=') {
                return Some(CompactString::from(val.trim()));
            }
        }
    }
    None
}

/// Reads the 12-byte `.git/index` header (`DIRC`, version, u32 big-endian entry count) in O(1).
fn read_index_entry_count(git_dir: &Path) -> Option<usize> {
    let mut f = fs::File::open(git_dir.join("index")).ok()?;
    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[..4] != b"DIRC" {
        return None;
    }
    let count = u32::from_be_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
    Some(count as usize)
}

fn collect_branches(git_dir: &Path) -> Vec<CompactString> {
    let heads_dir = git_dir.join("refs/heads");
    let mut out = Vec::new();
    let mut stack = vec![(heads_dir.clone(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let full_name = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if p.is_dir() {
                stack.push((p, full_name));
            } else {
                out.push(CompactString::from(full_name));
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspects_synthetic_git_repository() {
        let tmp = tempfile::tempdir().unwrap();
        let git_dir = tmp.path().join(".git");
        fs::create_dir_all(git_dir.join("refs/heads")).unwrap();
        fs::create_dir_all(git_dir.join("logs")).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            git_dir.join("refs/heads/main"),
            "1234567890abcdef1234567890abcdef12345678\n",
        )
        .unwrap();
        fs::write(
            git_dir.join("config"),
            "[remote \"origin\"]\n\turl = https://github.com/example/repo.git\n",
        )
        .unwrap();
        fs::write(
            git_dir.join("logs/HEAD"),
            "0000 1234 Alice <a@b.c> 1700000000 +0000\tcommit (initial): Initial commit\n",
        )
        .unwrap();
        let mut idx = Vec::new();
        idx.extend_from_slice(b"DIRC");
        idx.extend_from_slice(&2u32.to_be_bytes());
        idx.extend_from_slice(&42u32.to_be_bytes());
        fs::write(git_dir.join("index"), idx).unwrap();

        assert!(is_git_repo(tmp.path()));
        let info = inspect_git_repo(tmp.path()).unwrap();
        assert_eq!(info.branch.as_str(), "main");
        assert_eq!(info.head_sha.as_str(), "1234567");
        assert_eq!(info.tracked_files, 42);
        assert_eq!(info.last_commit_msg.as_str(), "Initial commit");
        assert_eq!(
            info.remote_url.as_deref(),
            Some("https://github.com/example/repo.git")
        );
    }
}
