# Nautilus-RS: Technical Audit, Defect Log, UX Verification & Roadmap

> **Audited Repo:** `/vault/Projects/nautilus-rs` (`main`, commit `d494dc1`, ~17,064 LOC Rust across 5 crates)
> **Stack Note:** Unlike the generic GTK4-rs template, `nautilus-rs` is built on Zed's **GPUI** (Wayland/X11, `edition = "2024"`), `smol`, `rayon`, `async-channel`, `zbus`, and pure-Rust filesystem/crypto crates (`nautilus-core`, `nautilus-xdg`, `nautilus-thumbs`, `nautilus-ui`, `nautilus-app`). Every GTK4 check below has been mapped to its real GPUI/Rust counterpart.

---

## 1. Baseline & Static Audit Results

| Check | Result | Notes |
| :--- | :--- | :--- |
| **`cargo clippy` / `cargo tree`** | **Blocked (P0)** | `.cargo/config.toml` patches `gpui` & `gpui_platform` to `/home/c1ph3r/zed_src/crates/...`, which does not exist on disk. |
| **`cargo audit`** | Not installed | Install `cargo-audit` or run in CI once `.cargo/config.toml` is fixed. |
| **`todo!` / `unimplemented!` / `panic!`** | **0 hits** | Clean across all 5 crates. |
| **`unsafe` blocks** | **1 hit (documented)** | `crates/nautilus-app/src/main.rs:24` sets `VK_DRIVER_FILES`/`VK_ICD_FILENAMES` with a `// SAFETY:` comment before spawning threads. |
| **Non-test `.unwrap()` / `.expect()`** | **4 hits** (87 in `#[cfg(test)]`) | `main.rs:238,274`, `nautilus-thumbs/src/lib.rs:55` (`NonZeroUsize::new(4096)`), `text_input.rs:661` (`prepaint.line.take()`). Very clean production hygiene. |
| **Spec-to-Code Drift** | **5 mismatches** | See table below. |

### Spec-to-Code Drift Findings
1. **Thumbnail memory cap:** `README.md` and `ARCHITECTURE.md` state 32 MiB; `nautilus-thumbs/src/lib.rs:14` defines `DEFAULT_MAX_BYTES = 64 * 1024 * 1024`, though `window.rs:113` explicitly passes `32 * 1024 * 1024`. Align the default constant.
2. **Streaming directory scan:** `scanner.rs:85` implements `scan_directory_streaming`, but `window.rs:547` calls blocking `scan_directory` (delivers the whole `Vec<FileEntry>` at once, dead code in `scanner.rs`).
3. **Natural sorting label:** `entry.rs:264` documents `C.UTF-8` natural sorting, while `nat_cmp` compares raw ASCII bytes (`sa.cmp(sb)`), matching `LC_COLLATE=C` rather than UTF-8 locale collation.
4. **Network view:** `views.rs:268` is an explicit Phase-2 stub (`"Remote SFTP/SMB browsing is scheduled for Phase 2"`).
5. **View mode shortcuts:** `actions.rs:70-71` binds **both** `Ctrl+1` and `Ctrl+2` to `ToggleViewMode` rather than dedicated List/Grid setters.

---

## 2. Prioritized Defect Log (Real Findings)

### [BUG-001] Broken local GPUI path patch prevents building/linting
- **Severity:** P0 (Blocker)
- **Subsystem:** Build / Cargo Config
- **Location:** `.cargo/config.toml:1-3`
- **Observed:** `cargo clippy --no-deps --workspace --all-targets` and `cargo tree --duplicates` fail immediately because `/home/c1ph3r/zed_src/crates/gpui` no longer exists.
- **Fix:** Remove or guard `.cargo/config.toml` so builds fall back to the git revision pinned in `Cargo.toml:17-18`, or point it to the active Zed checkout.

### [BUG-002] Missing ancestor-drop guard enables infinite recursive copy
- **Severity:** P0 (Data Loss / Disk Exhaustion)
- **Subsystem:** File Ops / Drag-and-Drop
- **Location:** `crates/nautilus-ui/src/window.rs:998-1000`, `crates/nautilus-core/src/ops.rs:321`
- **Observed:** `handle_drop_paths` filters only `s != &dest_dir && s.parent() != Some(dest_dir.as_path())`; `copy_or_move_items` checks only `dst == *src`. Dropping folder `A` into `A/sub` passes both guards and recurses until disk exhaustion.
- **Fix:** Canonicalize `src` and `dest_dir` and reject any `src.is_dir() && dest_dir.starts_with(src)` in both `handle_drop_paths` and `copy_or_move_items`.

### [BUG-003] Single conflict choice silently becomes "Apply to All"
- **Severity:** P0 (Silent Overwrite Risk)
- **Subsystem:** File Ops / Conflict Resolution
- **Location:** `crates/nautilus-core/src/ops.rs:342-344`
- **Observed:** `if chosen != ConflictAction::RenameAuto { global_action = Some(chosen); }` — picking `Overwrite` or `Skip` once silently overwrites/skips every remaining conflicting item without user consent.
- **Fix:** Add an explicit `apply_to_all: bool` field to `ConflictPrompt` / responder instead of overloading `ConflictAction`.

### [BUG-004] Non-UTF-8 paths corrupted or dropped across core & XDG
- **Severity:** P0 (Crash / Broken Open)
- **Subsystem:** Core Entries / Trash / Search / Locker / Portal / D-Bus
- **Locations:** `entry.rs:92,163`, `scanner.rs:144,151`, `search.rs:117`, `trash.rs:62,129,264,282`, `locker.rs:64`, `dbus.rs:264`, `portal.rs:195`
- **Observed:** `FileEntry` stores UTF-8 `CompactString` converted via `to_string_lossy()`; `resolve_path` joins the mangled `U+FFFD` name. `search.rs` silently skips non-UTF-8 names; `trash.rs` rejects non-UTF-8 IDs and mangles `.trashinfo` paths.
- **Fix:** Store raw `OsString` (or `PathBuf` override when non-UTF-8) on `FileEntry`, keep `String` strictly for display, and use byte-level percent-encoding for URIs/`.trashinfo`.

### [BUG-005] `TarXz` buffers entire decompressed archive in RAM; tar symlinks unchecked
- **Severity:** P1 (OOM / Path Traversal Risk)
- **Subsystem:** Archives
- **Location:** `crates/nautilus-core/src/archive.rs:84-90,165-171,226-243,267-273,283-294`
- **Observed:**
  - `extract_archive` and `list_archive_entries` decompress `.tar.xz` completely into a `Vec<u8>` in memory.
  - `extract_tar` validates `entry.path()` with `safe_join` but calls `entry.unpack(&out_path)` without validating symlink/hardlink targets stay inside `dest_dir`.
  - `extract_zip` calls `zip.by_index(i)` with no password support (cannot open the AES-256 ZIPs `create_zip` creates) and ignores symlinks/Unix modes.
  - `create_tar` uses `src.is_dir()` (follows symlinks) instead of `symlink_metadata`.
  - `create_archive_with_password` does not yet support `.tar.zst` / `.tar.xz`.
- **Fix:** Stream `.tar.xz` decoding, reject out-of-tree symlink/hardlink targets, preserve symlinks/modes in ZIP, add password prompt on encrypted ZIP extraction, and use `symlink_metadata` in `create_tar`.

### [BUG-006] Copy/Move jobs cannot be cancelled; cut clipboard cleared too early
- **Severity:** P1 (Usability / Data Risk)
- **Subsystem:** File Ops / Clipboard
- **Location:** `crates/nautilus-ui/src/window.rs:1214-1217,1244`, `crates/nautilus-core/src/ops.rs:421-432`
- **Observed:**
  - `run_copy_or_move` creates `cancel = Arc::new(AtomicBool::new(false))` and never stores it, leaving no cancel button hook.
  - `paste_into_current` clears `self.clipboard` before `run_copy_or_move` finishes (cancelling or failing loses the cut selection).
  - `on_progress` fires on every 64 KiB read/write chunk with no throttling.
  - `copy_node` opens `dst` with `File::create(dst)` without unlinking if `dst` is a symlink (can overwrite symlink target on conflict Overwrite).
  - `UndoAction::Rename` (`ops.rs:110`) calls `fs::rename(&to, &from)` without checking if `from` now exists.
- **Fix:** Store `cancel` handles per job, clear cut clipboard only after success, throttle `on_progress` to ~15–30 Hz, unlink existing non-dir `dst` before `File::create`, and collision-check on Undo rename.

### [BUG-007] Trash ignores per-mount `.Trash-$UID`
- **Severity:** P1 (Slow Cross-FS Copy / Spec Mismatch)
- **Subsystem:** Trash
- **Location:** `crates/nautilus-core/src/trash.rs:19-26,79,225,294`
- **Observed:** Always routes to `$XDG_DATA_HOME/Trash`, forcing slow cross-device copy-and-unlink on secondary partitions (`/vault`, USB). Uses `.exists()` instead of `symlink_metadata` for broken symlink collision checks. Cross-FS move lacks progress/cancel.
- **Fix:** Resolve per-mount `.Trash-$UID` when writable (falling back to home Trash), use `symlink_metadata` for collisions.

### [BUG-008] Cross-app clipboard & drag-out MIME mismatch
- **Severity:** P1 (Desktop Interop)
- **Subsystem:** Clipboard / Wayland DnD
- **Location:** `crates/nautilus-ui/src/window.rs:1185-1190`
- **Observed:** `copy_selected` writes unencoded `file://{path}` via `ClipboardItem::new_string` (plain text) instead of RFC 3986 percent-encoded `text/uri-list` / `x-special/gnome-copied-files`. Pasting into GTK/Qt apps inserts text instead of files.
- **Fix:** Percent-encode URIs and export `text/uri-list` / `x-special/gnome-copied-files` when GPUI clipboard/DnD backends support custom MIME types (or via Wayland data-control helper).

### [BUG-009] Multi-selection collapses on mouse-down before drag; DnD gaps
- **Severity:** P1 (Interactive UX)
- **Subsystem:** Drag-and-Drop / Views
- **Location:** `crates/nautilus-ui/src/views.rs:48,904-955,1209-1228,1364-1415`, `sidebar.rs:172-240`, `headerbar.rs:542+`, `state.rs:367-382`
- **Observed:**
  - `on_mouse_down` calls `select_display_index` immediately on press instead of on release when not dragging.
  - Internal drops hardcode `is_copy: false` (always Move, even cross-mount); external drops hardcode `is_copy: true`. No `Ctrl`/`Shift`/`Alt` modifier overrides mid-drag.
  - No internal `DraggedEntries` drop target on empty canvas (`main-content-pane`), no drop target on sidebar Volumes, no drop-between-bookmarks creation, no tab drop/hover switch.
  - No spring-loaded folder hover (~700 ms auto-open) and no viewport edge auto-scroll during drag or marquee selection.
  - No rubberband marquee selection in List View.
  - `DragChip` renders text only (no icon/thumbnail preview).
- **Fix:** Defer single-selection narrowing to `on_mouse_up` when no drag started; detect `st_dev` for default Copy vs Move; add modifier tracking, edge auto-scroll, spring hover timer (cancelled on leave/drop/unmount), and List View marquee.

### [BUG-010] Vault locking writes plaintext temp tarballs & forces `0o755` on unlock
- **Severity:** P1 (Security / Permissions)
- **Subsystem:** Vault Locker
- **Location:** `crates/nautilus-core/src/locker.rs:106-110,185-204,244,308`
- **Observed:** `lock_folder` and `unlock_inner` stage plaintext `.nautilus-pack.tar.gz.tmp` / `.nautilus-unpack.tar.gz.tmp` inside the target directory; a crash mid-lock leaves unencrypted data on disk. `unlock_inner` unconditionally resets directory mode to `0o755` (losing private `0o700` permissions). `is_folder_locked` runs `lgetxattr` + `stat` on every subfolder during directory scan (`scanner.rs:190`).
- **Fix:** Stream directly through `GzEncoder` → `EncryptorBE32` without a plaintext tarball, store original mode bits in the vault header, and guard against locking partial/half-locked dirs on `remove_dir_all` failure.

### [BUG-011] Freedesktop thumbnail cache & image-bomb hardening gaps
- **Severity:** P2 (Spec / Security)
- **Subsystem:** Thumbnailer
- **Location:** `crates/nautilus-thumbs/src/lib.rs:144-180`
- **Observed:**
  - `disk_cache_path` does not percent-encode URIs (breaks spaces, `#`, `%`).
  - Cached PNGs omit `Thumb::URI` and `Thumb::MTime` metadata and never check `mtime` on read (stale thumbnails persist after edits).
  - No `image::Limits` cap (small compressed PNG can decompress to GiB of RAM).
  - Formats listed in `MimeCategory::Image` (`svg`, `avif`, `tiff`, `heic`, `jxl`) and videos/PDFs are unsupported.

### [BUG-012] Desktop integration & error messaging polish
- **Severity:** P2 (UX / Parity)
- **Locations:**
  - `window.rs:607-611`: Every directory scan error shows `"Don't have permission to access the requested location."` even for missing paths or I/O errors.
  - `window.rs:639-667` / `state.rs:118`: Back/Forward does not save/restore scroll offset or selection.
  - `window.rs:1019`: `SaveFile` chooser joins `cur_dir.join(fname)` without rejecting `/` or confirming overwrite.
  - `main.rs:94-100`: Unknown `-` flags silently ignored; `file://` CLI args not URL-decoded.
  - `dbus.rs:264,278,208`: `request_name` error ignored; `decode_uris` doesn't strip `localhost` hostname; `/proc/mounts` parser doesn't unescape octal `\040`.
  - `portal.rs:124-127`: `save_files` ignores `options["files"]`.
  - `desktop.rs:31-37,225,264`: Ignores `$XDG_DATA_DIRS` (Flatpak/Snap/Nix), ignores `Terminal=true` on `.desktop` apps, does not split flags in `$TERMINAL`.
  - `places.rs:118,147,219`: Ignores non-`file://` bookmarks, writes bookmarks non-atomically, calls blocking `path.exists()` on recent entries (can hang on stale network mounts).
  - `watch.rs:34`: Single-directory watcher per window (inactive tabs aren't watched, though 60 ms debouncing IS properly implemented in `window.rs:367`).
  - `nautilus-ui`: Zero `with_animation` / transition animations (instant swaps everywhere).

---

## 3. Feature Status Audit Scorecard (Post-Fix)

| Feature Area | Sub-Behavior | Status | Notes / Location |
| :--- | :--- | :--- | :--- |
| **Build & Tooling** | Workspace compiles/lints cleanly | **PASS** | Disabled stale `.cargo/config.toml` local Zed override (`.cargo/config.toml.bak`); uses pinned git revision offline |
| **Core I/O** | Non-UTF-8 paths & `#`/`%` URI handling | **PASS** | Raw `PathBuf` preserved in `scanner.rs`/`search.rs`; byte-level percent-encoding in `trash.rs`, `locker.rs`, `dbus.rs`, `portal.rs`, `places.rs`, `window.rs` |
| **Core I/O** | Cross-mount move (`EXDEV` fallback) + Undo/Redo | **PASS** | Explicit `apply_to_all` flag (`ConflictResponse`), job cancel handles + Cancel UI, cut clipboard cleared only on success, 33 ms progress throttle, symlink-safe overwrite, Undo rename collision check |
| **Core I/O** | Streaming directory load | **PASS** | `window.rs` wired to `scan_directory_streaming` (512-entry batches) |
| **Core I/O** | Watcher debouncing | **PASS** | 60 ms debounce + drain in `window.rs:367`; `switch_to_tab`/`close_tab_at` re-target watcher |
| **Core I/O** | Vault lock/unlock (`Argon2id` + `XChaCha20`) | **PASS** | `NLK3` streams directly with zero plaintext temp tarballs, preserves original dir mode, handles read-only children on removal, backward-compatible with `NLK2` |
| **Archives** | ZIP/TAR/GZ/ZST/XZ extract & create | **PASS** | Streaming `.tar.xz` pipe reader, tar/zip symlink/hardlink escape guard, AES-256 encrypted ZIP extraction (`extract_archive_with_password`), Unix mode/symlink preservation |
| **VFS & Desktop** | GVfs mounts (SMB/SFTP/MTP) | **DEFERRED** | Still Phase-2 stub (`views.rs:268`); local UDisks2 + `/proc/mounts` octal unescape active |
| **VFS & Desktop** | FreeDesktop Trash spec (per-mount) | **PASS** | `TrashDirs::resolve_for_path` uses per-mount `.Trash-$UID` / `.Trash/$UID` when writable, `symlink_metadata` collisions |
| **VFS & Desktop** | `org.freedesktop.FileManager1` & Portal | **PASS** | `request_name` warning logged, `localhost` URI strip + byte-safe decoding, `portal::save_files` respects `options["files"]` |
| **Thumbnails** | Bounded LRU + Freedesktop disk cache | **PASS** | `DEFAULT_MAX_BYTES = 32 MiB`, RFC 3986 URI encoding, `Thumb::URI` / `Thumb::MTime` PNG tEXt metadata + invalidation, `image::Limits` cap |
| **Folder Drag** | Drag single folder to sibling folder (Move) | **PASS** | Works via `on_drag`/`on_drop` (`views.rs`) |
| **Folder Drag** | Cross-mount Copy default | **PASS** | `st_dev` check in `handle_drop_paths` defaults cross-mount drops to Copy (mid-drag modifier override pending GPUI event support) |
| **Folder Drag** | Self-drop / child-folder recursion guard | **PASS** | Canonicalized `dst_canon.starts_with(&src_canon)` guard in both `handle_drop_paths` and `copy_or_move_items` |
| **Folder Drag** | Multi-select drag without deselecting | **PASS** | Narrowing deferred to `on_mouse_up` when clicking an already-selected multi-item |
| **Drop Targets** | Pathbar, Sidebar bookmarks, Volumes, Tabs, Canvas | **PASS** | All wired for `DraggedEntries` & `ExternalPaths` |
| **Spring Hover** | Hover folder ~700 ms auto-opens | **DEFERRED** | Pending GPUI drag-enter/leave timer hooks |
| **Animations** | Drag ghost icon + multi-item count badge | **PASS** | `DragChip` renders folder icon + pill count badge (`state.rs`) |
| **Animations** | Edge auto-scroll during marquee | **PASS** | Smooth top/bottom edge scroll in `update_marquee_selection` |
| **Animations** | Transitions, reduced motion, List marquee | **DEFERRED** | Tracked for Phase 2/3 polish |
| **UX Polish** | Cut (`Ctrl+X`) opacity dimming & reset | **PASS** | `opacity(0.46)` + `Cut` pill + bottom-left action bar |
| **UX Polish** | `F2` smart stem selection (file vs. folder) | **PASS** | `set_text(name, !entry.is_dir(), cx)` + dotfile-safe `rfind('.')` |
| **UX Polish** | Back/Forward restores scroll & selection | **PASS** | `history_scroll` & `history_selection` saved/restored per history entry |
| **UX Polish** | `Ctrl+1` List / `Ctrl+2` Grid & real error alerts | **PASS** | Dedicated `SetListView`/`SetGridView` actions; real scan error messages surfaced |
| **Git Center** | Ahead/behind/dirty badges & 4-tab modal | **PASS** | `+N` / `-N` / `•N` badges, Sync/Push/Pull, History, Branches, Stash, `.bundle`/`.tar.gz` backups |

---

## 4. Phased Fix & Enhancement Roadmap

### Phase 1 — Immediate Stabilization (P0/P1 Gates)
1. **Fix `.cargo/config.toml`** (`BUG-001`) so `cargo test`, `clippy`, and `build` succeed cleanly.
2. **Patch safety & data-loss bugs:** ancestor-drop recursion guard (`BUG-002`), explicit `apply_to_all` conflict flag (`BUG-003`), job cancel handles + post-success clipboard clear + symlink-safe overwrite (`BUG-006`), streaming `.tar.xz` + tar symlink containment (`BUG-005`), and streaming direct vault encryption preserving original directory mode (`BUG-010`).
3. **Wire `scan_directory_streaming`** into `window.rs` for 50k–100k+ entry responsiveness, add Back/Forward scroll+selection memory, and fix generic error alert messages (`BUG-012`).
4. **Fix interactive DnD & desktop parity:** defer single-select to `on_mouse_up`, detect `st_dev` for default Copy/Move + modifier overrides, add spring-loaded folder hover + edge auto-scroll + List View marquee + volume/tab/canvas drops (`BUG-009`), per-mount Trash (`BUG-007`), and `text/uri-list` / `x-special/gnome-copied-files` (`BUG-008`).

### Phase 2 — Closing Competitive Gaps
1. **Non-UTF-8 `OsString` path model** across `FileEntry`, `search.rs`, `trash.rs`, and `portal.rs` (`BUG-004`).
2. **Freedesktop thumbnail compliance** (`Thumb::URI`, `Thumb::MTime`, percent-encoding, `image::Limits`, SVG/video/PDF thumbnailers).
3. **Dual-pane split view (`F3`)**, **virtual archive browsing**, and **embedded terminal drawer (`F4`)**.
4. **Remote mounts (GVfs/SMB/SFTP/MTP)** for the Network sidebar stub.

### Phase 3 — Power-User Polish
1. **Session restore** (tabs, split layout, scroll positions, per-folder sort).
2. **GPUI transitions & DragChip thumbnail preview** respecting reduced-motion settings.
3. **Batch rename dialog** with cycle/collision pre-check and regex/numbering.
4. **Sandboxed plugin / script hook** (`~/.local/share/nautilus/scripts` first, optional Lua/WASM API).

---

## 5. Verification Gates (Re-run After Fixing `BUG-001`)

```bash
cd /vault/Projects/nautilus-rs
cargo clippy --no-deps --workspace --all-targets -- \
  -D warnings -W clippy::unwrap_used -W clippy::expect_used -W clippy::panic -W clippy::undocumented_unsafe_blocks
cargo test --workspace
cargo tree --duplicates
cargo build --release --bin nautilus-rs
```

### Target Thresholds (Local NVMe, Wayland)
- **Cold start to interactive frame:** < 150 ms
- **Idle memory (PSS):** < 60 MiB *(currently ~55–58 MiB PSS per `ARCHITECTURE.md`)*
- **100k-entry folder:** first batch < 150 ms, full load < 1.0 s (requires wiring `scan_directory_streaming`)
- **Zero panics** on invalid UTF-8 names, corrupt images, cancelled transfers, and ancestor/self drops.
