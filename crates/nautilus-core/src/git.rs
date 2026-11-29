use anyhow::{Context, Result};
use chrono::Local;
use compact_str::CompactString;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitFolderSummary {
    pub repo_root: PathBuf,
    pub branch: CompactString,
    pub upstream: Option<CompactString>,
    pub ahead: usize,
    pub behind: usize,
    pub staged: usize,
    pub modified: usize,
    pub untracked: usize,
    pub conflicted: usize,
    pub has_upstream: bool,
    pub has_commits: bool,
}

impl GitFolderSummary {
    pub fn dirty_total(&self) -> usize {
        self.staged + self.modified + self.untracked + self.conflicted
    }

    pub fn is_unpushed(&self) -> bool {
        self.ahead > 0 || (self.has_commits && !self.has_upstream)
    }

    pub fn status_badge(&self) -> String {
        let mut parts = Vec::new();
        if self.ahead > 0 {
            parts.push(format!("+{}", self.ahead));
        } else if !self.has_upstream && self.has_commits {
            parts.push("+1".to_string());
        }
        if self.behind > 0 {
            parts.push(format!("-{}", self.behind));
        }
        let dirty = self.dirty_total();
        if dirty > 0 {
            parts.push(format!("•{dirty}"));
        }
        if parts.is_empty() {
            if self.branch.is_empty() {
                "git".to_string()
            } else {
                self.branch.to_string()
            }
        } else {
            parts.join(" ")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFileChange {
    pub path: String,
    pub index_status: char,
    pub worktree_status: char,
}

impl GitFileChange {
    pub fn is_staged(&self) -> bool {
        !matches!(self.index_status, '.' | ' ' | '?')
    }

    pub fn is_untracked(&self) -> bool {
        self.index_status == '?' && self.worktree_status == '?'
    }

    pub fn badge_char(&self) -> char {
        if self.index_status == 'U' || self.worktree_status == 'U' {
            '!'
        } else if self.is_untracked() {
            '?'
        } else if self.is_staged() && self.worktree_status == '.' {
            '+'
        } else if self.worktree_status != '.' && self.worktree_status != ' ' {
            self.worktree_status
        } else {
            self.index_status
        }
    }
}

#[derive(Clone, Debug)]
pub struct GitCommitEntry {
    pub hash: CompactString,
    pub short_hash: CompactString,
    pub author: CompactString,
    pub relative_time: CompactString,
    pub subject: String,
    pub refs: String,
    pub is_unpushed: bool,
}

#[derive(Clone, Debug)]
pub struct GitStashEntry {
    pub reference: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct GitBackupFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct GitDashboardData {
    pub repo_root: PathBuf,
    pub info: GitRepoInfo,
    pub summary: GitFolderSummary,
    pub changes: Vec<GitFileChange>,
    pub commits: Vec<GitCommitEntry>,
    pub stashes: Vec<GitStashEntry>,
    pub tags: Vec<String>,
    pub remote_branches: Vec<String>,
    pub backups: Vec<GitBackupFile>,
}

#[inline]
pub fn is_git_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

pub fn find_git_root(dir: &Path) -> Option<PathBuf> {
    find_dot_git(dir).and_then(|dg| dg.parent().map(Path::to_path_buf))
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
        let branch_name = ref_trim.strip_prefix("refs/heads/").unwrap_or(ref_trim);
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

pub fn inspect_git_status_full(dir: &Path) -> Option<(GitFolderSummary, Vec<GitFileChange>)> {
    let root = find_git_root(dir)?;
    let out = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["status", "--porcelain=v2", "--branch", "-uall"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let mut summary = GitFolderSummary {
        repo_root: root,
        ..Default::default()
    };
    let mut changes = Vec::new();

    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("# branch.oid ") {
            summary.has_commits = rest.trim() != "(initial)";
        } else if let Some(rest) = line.strip_prefix("# branch.head ") {
            summary.branch = CompactString::from(rest.trim());
        } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
            let u = rest.trim();
            if !u.is_empty() {
                summary.has_upstream = true;
                summary.upstream = Some(CompactString::from(u));
            }
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            for tok in rest.split_whitespace() {
                if let Some(a) = tok.strip_prefix('+') {
                    summary.ahead = a.parse().unwrap_or(0);
                } else if let Some(b) = tok.strip_prefix('-') {
                    summary.behind = b.parse().unwrap_or(0);
                }
            }
        } else if let Some(path) = line.strip_prefix("? ") {
            summary.untracked += 1;
            changes.push(GitFileChange {
                path: path.to_string(),
                index_status: '?',
                worktree_status: '?',
            });
        } else if line.starts_with("1 ") || line.starts_with("2 ") || line.starts_with("u ") {
            let mut parts = line.split_whitespace();
            let kind = parts.next().unwrap_or("");
            let xy = parts.next().unwrap_or("..");
            let mut chars = xy.chars();
            let x = chars.next().unwrap_or('.');
            let y = chars.next().unwrap_or('.');

            if kind == "u" {
                summary.conflicted += 1;
            } else {
                if x != '.' {
                    summary.staged += 1;
                }
                if y != '.' {
                    summary.modified += 1;
                }
            }

            let path = if kind == "2" {
                // Format: 2 XY sub mH mI mW hH hI Xscore path\torigPath
                line.split('\t')
                    .next()
                    .and_then(|left| left.splitn(10, ' ').nth(9))
                    .unwrap_or("")
                    .to_string()
            } else if kind == "u" {
                line.splitn(11, ' ').nth(10).unwrap_or("").to_string()
            } else {
                line.splitn(9, ' ').nth(8).unwrap_or("").to_string()
            };

            if !path.is_empty() {
                changes.push(GitFileChange {
                    path,
                    index_status: if kind == "u" { 'U' } else { x },
                    worktree_status: if kind == "u" { 'U' } else { y },
                });
            }
        }
    }

    if summary.has_commits
        && !summary.has_upstream
        && let Ok(cnt) = Command::new("git")
            .arg("-C")
            .arg(&summary.repo_root)
            .args(["rev-list", "--count", "HEAD"])
            .output()
        && cnt.status.success()
    {
        summary.ahead = String::from_utf8_lossy(&cnt.stdout)
            .trim()
            .parse()
            .unwrap_or(1);
    }

    Some((summary, changes))
}

pub fn inspect_git_summary(dir: &Path) -> Option<GitFolderSummary> {
    inspect_git_status_full(dir).map(|(s, _)| s)
}

pub fn load_git_dashboard(dir: &Path) -> Option<GitDashboardData> {
    let info = inspect_git_repo(dir)?;
    let (summary, changes) = inspect_git_status_full(dir)?;
    let root = &summary.repo_root;

    let unpushed_hashes: HashSet<String> = if summary.has_commits {
        let rev_range = if summary.has_upstream {
            "@{u}..HEAD"
        } else {
            "HEAD"
        };
        run_git_raw(root, &["rev-list", rev_range])
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        HashSet::new()
    };

    let mut commits = Vec::new();
    if summary.has_commits
        && let Ok(log_out) = run_git_raw(
            root,
            &[
                "log",
                "-n",
                "40",
                "--format=%H\x1f%h\x1f%an\x1f%ar\x1f%s\x1f%D",
            ],
        )
    {
        for line in log_out.lines() {
            let cols: Vec<&str> = line.split('\x1f').collect();
            if cols.len() >= 5 {
                let hash = cols[0].trim();
                commits.push(GitCommitEntry {
                    hash: CompactString::from(hash),
                    short_hash: CompactString::from(cols[1].trim()),
                    author: CompactString::from(cols[2].trim()),
                    relative_time: CompactString::from(cols[3].trim()),
                    subject: cols[4].trim().to_string(),
                    refs: cols.get(5).map(|s| s.trim().to_string()).unwrap_or_default(),
                    is_unpushed: unpushed_hashes.contains(hash),
                });
            }
        }
    }

    let mut stashes = Vec::new();
    if let Ok(stash_out) = run_git_raw(root, &["stash", "list", "--format=%gd\x1f%s"]) {
        for line in stash_out.lines() {
            if let Some((r, msg)) = line.split_once('\x1f') {
                stashes.push(GitStashEntry {
                    reference: r.trim().to_string(),
                    message: msg.trim().to_string(),
                });
            }
        }
    }

    let tags: Vec<String> = run_git_raw(root, &["tag", "--sort=-creatordate"])
        .unwrap_or_default()
        .lines()
        .take(20)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let remote_branches: Vec<String> =
        run_git_raw(root, &["branch", "-r", "--format=%(refname:short)"])
            .unwrap_or_default()
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.ends_with("/HEAD"))
            .collect();

    let backups = list_git_backups(root);

    Some(GitDashboardData {
        repo_root: root.clone(),
        info,
        summary,
        changes,
        commits,
        stashes,
        tags,
        remote_branches,
        backups,
    })
}

pub fn git_backup_dir_for(repo_root: &Path) -> PathBuf {
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let name = repo_root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".to_string());
    base.join("Backups").join("nautilus-git").join(name)
}

pub fn list_git_backups(repo_root: &Path) -> Vec<GitBackupFile> {
    let dir = git_backup_dir_for(repo_root);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<GitBackupFile> = rd
        .flatten()
        .filter_map(|de| {
            let p = de.path();
            let meta = fs::metadata(&p).ok()?;
            if !meta.is_file() {
                return None;
            }
            Some(GitBackupFile {
                name: de.file_name().to_string_lossy().into_owned(),
                size: meta.len(),
                path: p,
            })
        })
        .collect();
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

pub fn git_init(dir: &Path) -> Result<String> {
    run_git_checked(dir, &["init", "-b", "main"])
        .or_else(|_| run_git_checked(dir, &["init"]))
}

pub fn git_fetch(dir: &Path) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["fetch", "--all", "--prune"])
}

pub fn git_pull(dir: &Path) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["pull", "--rebase", "--autostash"])
}

pub fn git_push(dir: &Path) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    let summary = inspect_git_summary(&root).context("Failed to inspect Git status")?;
    if summary.has_upstream {
        run_git_checked(&root, &["push"])
    } else {
        let branch = if summary.branch.is_empty() {
            "main"
        } else {
            summary.branch.as_str()
        };
        run_git_checked(&root, &["push", "-u", "origin", branch])
    }
}

pub fn git_sync(dir: &Path) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    let summary = inspect_git_summary(&root).context("Failed to inspect Git status")?;
    let mut log = Vec::new();
    if let Ok(f) = run_git_checked(&root, &["fetch", "--all", "--prune"])
        && !f.trim().is_empty()
    {
        log.push(f);
    }
    if summary.has_upstream {
        let pull = run_git_checked(&root, &["pull", "--rebase", "--autostash"])?;
        if !pull.trim().is_empty() {
            log.push(pull);
        }
    }
    let push = git_push(&root)?;
    if !push.trim().is_empty() {
        log.push(push);
    }
    if log.is_empty() {
        Ok("Already up to date and pushed.".to_string())
    } else {
        Ok(log.join("\n"))
    }
}

pub fn git_stage_path(dir: &Path, rel_path: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["add", "--", rel_path])
}

pub fn git_unstage_path(dir: &Path, rel_path: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    let has_commits = inspect_git_summary(&root).is_some_and(|s| s.has_commits);
    if has_commits {
        run_git_checked(&root, &["reset", "HEAD", "--", rel_path])
    } else {
        run_git_checked(&root, &["rm", "--cached", "--", rel_path])
    }
}

pub fn git_stage_all(dir: &Path) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["add", "-A"])
}

pub fn git_unstage_all(dir: &Path) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    let has_commits = inspect_git_summary(&root).is_some_and(|s| s.has_commits);
    if has_commits {
        run_git_checked(&root, &["reset", "HEAD"])
    } else {
        run_git_checked(&root, &["rm", "-r", "--cached", "."])
    }
}

pub fn git_discard_path(dir: &Path, rel_path: &str, untracked: bool) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    if untracked {
        run_git_checked(&root, &["clean", "-fd", "--", rel_path])
    } else {
        run_git_checked(&root, &["checkout", "--", rel_path])
    }
}

pub fn git_commit(dir: &Path, message: &str) -> Result<String> {
    let trimmed = message.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Commit message cannot be empty");
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["commit", "-m", trimmed])
}

pub fn git_diff_file(dir: &Path, rel_path: &str, staged: bool) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    if staged {
        run_git_raw(&root, &["diff", "--cached", "--", rel_path])
    } else {
        run_git_raw(&root, &["diff", "--", rel_path])
    }
}

pub fn git_show_commit(dir: &Path, sha: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_raw(&root, &["show", "--stat", "--patch", sha])
}

pub fn git_checkout_branch(dir: &Path, branch: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["checkout", branch])
}

pub fn git_create_branch(dir: &Path, name: &str) -> Result<String> {
    let trimmed = name.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Branch name cannot be empty");
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["checkout", "-b", trimmed])
}

pub fn git_merge_branch(dir: &Path, branch: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["merge", branch])
}

pub fn git_delete_branch(dir: &Path, branch: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["branch", "-d", branch])
}

pub fn git_revert_commit(dir: &Path, sha: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["revert", "--no-edit", sha])
}

pub fn git_create_tag(dir: &Path, tag: &str) -> Result<String> {
    let trimmed = tag.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Tag name cannot be empty");
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["tag", trimmed])
}

pub fn git_set_remote(dir: &Path, url: &str) -> Result<String> {
    let trimmed = url.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Remote URL cannot be empty");
    let root = find_git_root(dir).context("Not a Git repository")?;
    if run_git_raw(&root, &["remote", "get-url", "origin"]).is_ok() {
        run_git_checked(&root, &["remote", "set-url", "origin", trimmed])
    } else {
        run_git_checked(&root, &["remote", "add", "origin", trimmed])
    }
}

pub fn git_stash_push(dir: &Path, message: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    let trimmed = message.trim();
    if trimmed.is_empty() {
        run_git_checked(&root, &["stash", "push", "-u"])
    } else {
        run_git_checked(&root, &["stash", "push", "-u", "-m", trimmed])
    }
}

pub fn git_stash_apply(dir: &Path, reference: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["stash", "apply", reference])
}

pub fn git_stash_pop(dir: &Path, reference: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["stash", "pop", reference])
}

pub fn git_stash_drop(dir: &Path, reference: &str) -> Result<String> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    run_git_checked(&root, &["stash", "drop", reference])
}

pub fn git_create_bundle_backup(dir: &Path) -> Result<PathBuf> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    let summary = inspect_git_summary(&root).context("Failed to inspect Git repository")?;
    anyhow::ensure!(
        summary.has_commits,
        "Repository has no commits yet — commit at least once before bundling."
    );
    let out_dir = git_backup_dir_for(&root);
    fs::create_dir_all(&out_dir)?;

    let repo_name = root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".to_string());
    let safe_branch = summary.branch.replace(['/', '\\', ' '], "_");
    let ts = Local::now().format("%Y%m%d-%H%M%S");
    let dest = out_dir.join(format!("{repo_name}-{safe_branch}-{ts}.bundle"));

    let out_str = dest.to_string_lossy().into_owned();
    run_git_checked(&root, &["bundle", "create", &out_str, "--all"])?;
    Ok(dest)
}

pub fn git_create_archive_backup(dir: &Path) -> Result<PathBuf> {
    let root = find_git_root(dir).context("Not a Git repository")?;
    let summary = inspect_git_summary(&root).context("Failed to inspect Git repository")?;
    anyhow::ensure!(
        summary.has_commits,
        "Repository has no commits yet — use Compress or commit before exporting."
    );
    let out_dir = git_backup_dir_for(&root);
    fs::create_dir_all(&out_dir)?;

    let repo_name = root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".to_string());
    let safe_branch = summary.branch.replace(['/', '\\', ' '], "_");
    let ts = Local::now().format("%Y%m%d-%H%M%S");
    let dest = out_dir.join(format!("{repo_name}-{safe_branch}-{ts}.tar.gz"));

    let out_str = dest.to_string_lossy().into_owned();
    run_git_checked(
        &root,
        &["archive", "--format=tar.gz", "-o", &out_str, "HEAD"],
    )?;
    Ok(dest)
}

fn run_git_raw(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .with_context(|| format!("Failed to spawn git {:?}", args))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        let msg = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            stderr.trim().to_string()
        };
        anyhow::bail!("{}", msg);
    }
    Ok(stdout)
}

fn run_git_checked(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .with_context(|| format!("Failed to spawn git {:?}", args))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        let err = match (stdout.is_empty(), stderr.is_empty()) {
            (false, false) => format!("{stderr}\n{stdout}"),
            (true, false) => stderr,
            (false, true) => stdout,
            (true, true) => format!("git {:?} exited with {}", args, out.status),
        };
        anyhow::bail!("{}", err);
    }
    Ok(match (stdout.is_empty(), stderr.is_empty()) {
        (false, false) => format!("{stdout}\n{stderr}"),
        (false, true) => stdout,
        (true, false) => stderr,
        (true, true) => "Done".to_string(),
    })
}

fn find_dot_git(start: &Path) -> Option<PathBuf> {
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
    let mut stack = vec![(heads_dir, String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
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

    #[test]
    fn git_remote_ahead_behind_commit_push_stash_and_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("origin.git");
        let work = tmp.path().join("work");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&work).unwrap();

        assert!(
            Command::new("git")
                .args(["init", "--bare", "-b", "main"])
                .arg(&bare)
                .status()
                .unwrap()
                .success()
        );
        git_init(&work).unwrap();
        run_git_checked(&work, &["config", "user.name", "Test User"]).unwrap();
        run_git_checked(&work, &["config", "user.email", "test@example.com"]).unwrap();
        git_set_remote(&work, &bare.to_string_lossy()).unwrap();

        fs::write(work.join("README.md"), "hello").unwrap();
        git_stage_all(&work).unwrap();
        git_commit(&work, "Initial commit").unwrap();

        // Local commit not pushed yet -> is_unpushed == true, ahead == 1
        let s1 = inspect_git_summary(&work).unwrap();
        assert!(s1.has_commits);
        assert!(!s1.has_upstream);
        assert_eq!(s1.ahead, 1);
        assert!(s1.is_unpushed());

        // First push sets upstream
        git_push(&work).unwrap();
        let s2 = inspect_git_summary(&work).unwrap();
        assert!(s2.has_upstream);
        assert_eq!(s2.ahead, 0);
        assert!(!s2.is_unpushed());

        // Second commit -> ahead == 1
        fs::write(work.join("notes.txt"), "v2").unwrap();
        git_stage_all(&work).unwrap();
        git_commit(&work, "Add notes").unwrap();

        let dash = load_git_dashboard(&work).unwrap();
        assert_eq!(dash.summary.ahead, 1);
        assert!(dash.commits[0].is_unpushed);
        assert!(!dash.commits[1].is_unpushed);

        // Stash untracked + modified worktree item
        fs::write(work.join("temp.txt"), "wip").unwrap();
        git_stash_push(&work, "wip temp").unwrap();
        let dash_stash = load_git_dashboard(&work).unwrap();
        assert_eq!(dash_stash.stashes.len(), 1);
        git_stash_pop(&work, "stash@{0}").unwrap();
        assert!(work.join("temp.txt").exists());

        // Sync pushes commit
        git_sync(&work).unwrap();
        let s3 = inspect_git_summary(&work).unwrap();
        assert_eq!(s3.ahead, 0);
        assert!(!s3.is_unpushed());

        // Bundle backup creation
        let bundle = git_create_bundle_backup(&work).unwrap();
        assert!(bundle.is_file());
        let _ = fs::remove_dir_all(bundle.parent().unwrap());
    }
}
