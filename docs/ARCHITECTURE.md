# Architecture Overview

`nautilus-rs` is split into five focused crates inside a single Cargo workspace so filesystem, cryptography, XDG integration, thumbnailing, and GPUI rendering remain cleanly separated.

## Crate Map

| Crate | Purpose |
| :--- | :--- |
| `nautilus-core` | Pure-Rust filesystem primitives: compact `FileEntry`, `C.UTF-8` natural sorting (`nat_cmp`), parallel directory scanning & live `notify` watching, multi-threaded recursive search, copy/move/conflict engine with symmetric undo/redo stack, FreeDesktop Trash (`~/.local/share/Trash`), ZIP (AES-256) & TAR/GZ/XZ/ZST archives, pure-Rust `.git` inspector + Git command/sync/history/stash/backup engine (`git.rs`), and Argon2id + XChaCha20-Poly1305 vault locking (`locker.rs`). |
| `nautilus-xdg` | GTK4/Libadwaita CSS color theme & palette loader, SVG fixed-geometry palette-tinted folder icon generator (`folder_svg.rs`), Adwaita/XDG icon indexer (`icons.rs`), `.desktop` app launcher registry & universal `open_in_terminal`, GTK bookmarks & Starred persistence, `zbus` FileManager1 + UDisks2 volumes + `org.freedesktop.impl.portal.FileChooser` portal backend (`portal.rs`). |
| `nautilus-thumbs` | Background worker pool decoding image previews (`png`, `jpeg`, `webp`, `gif`, `bmp`, `ico`) capped by a strict **32 MiB** LRU memory budget. |
| `nautilus-ui` | GPUI interface: split headerbar with editable pathbar & live Git ahead/behind pill, rounded Libadwaita sidebar with drag-and-drop & volume controls, virtualized Grid/List `uniform_list` views with Cut/Copy & Git badges, bottom-left clipboard action bar, bottom-right Type-to-Search box, 4-tab Git Center modal (`git_modal.rs`), Quick Preview modal, Properties modal, Alert/New Folder/Compress/Lock/Unlock dialogs, and Chooser/Saver bottom action bar. |
| `nautilus-app` | Binary entry point (`nautilus-rs`), hardware Vulkan ICD selection (`VK_DRIVER_FILES` preferring hardware GPU over Lavapipe software rasterizer), `env_logger` initialization, CLI commands (`lock`, `unlock`, `status`, `--chooser`, `--save`, `--select-folder`, `--portal-daemon`), and multi-window D-Bus portal orchestration. |

---

## Password-Locked Vault & Auto Re-Lock Lifecycle

1. **Encryption (`lock_folder`)**:
   - Packs all folder children into a compressed tar stream (`GzEncoder`) and encrypts in 64 KiB chunks using **XChaCha20-Poly1305** (`EncryptorBE32`) with a **256-bit key derived via Argon2id** and random 16-byte salt + 19-byte nonce into `.nautilus-vault.nlk`.
   - Removes plaintext children, tags the directory with `user.nautilus.locked = "1"` xattr (plus `~/.local/share/nautilus-rs/locked_dirs.txt` fallback), and sets `chmod 0o000`. Terminal commands (`cd`, `ls`, `cat`) immediately fail with `Permission denied`.
2. **Unlocking & Session Auto-Relock**:
   - Unlocking decrypts back into the directory (`0o755`) and, with **Auto re-lock** enabled (default), caches the `Zeroizing<String>` password in memory inside `NautilusWindow::session_vaults`.
   - Inside an unlocked vault, a subtle banner provides 1-click **Lock Now** and **Remove Lock** actions.
   - Navigating away so no open tab remains inside the vault (or closing the window via `on_window_should_close`) automatically re-runs `lock_folder` without re-prompting for the password and zeroizes the in-memory secret.

---

## Memory Footprint Notes

Measured on Wayland (RADV AMD GPU):
- **Proportional Set Size (`Pss`)**: ~55–58 MiB
- **Rust `[heap]`**: ~10.2–10.5 MiB
- **`Rss` (~135 MiB)** includes ~85–90 MiB of shared read-only GPU/LLVM `.so` mappings (`libLLVM`, `libgallium`, `libvulkan_radeon`) required by `gpui_wgpu` and shared across active Wayland GPU clients. Hardware ICD preference avoids loading `libvulkan_lvp.so`, `IconIndex` skips 16–32 px redundant bitmap subtrees, `DesktopRegistry` loads lazily on first menu/Open-With use, and thumbnails stay bounded to 32 MiB.

---

## Using a Local Zed Checkout

If you develop alongside a local checkout of Zed (`zed_src`), keep `Cargo.toml` portable for upstream users and add an untracked local override in `.cargo/config.toml`:

```toml
[patch."https://github.com/zed-industries/zed.git"]
gpui = { path = "/path/to/zed_src/crates/gpui" }
gpui_platform = { path = "/path/to/zed_src/crates/gpui_platform" }
```
