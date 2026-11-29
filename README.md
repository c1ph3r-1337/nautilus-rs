# nautilus-rs

A fast, pure-Rust GNOME Files (Nautilus 51.1) remake built on Zed's **GPUI** GPU-accelerated rendering stack (Wayland / X11) with a Libadwaita-inspired borderless aesthetic, encrypted password-locked folders, full built-in **Git Center** (ahead/unpushed badges, Sync/Push/Pull, History, Branches, Stash & `.bundle`/`.tar.gz` Backups), symmetric `Ctrl+Z`/`Ctrl+Shift+Z` Undo/Redo, Cut/Copy visual cues, Quick Preview, and XDG FileChooser portal integration.

---

## Why `nautilus-rs`? (Beyond a Standard File Manager)

Most Linux file managers stop at copying files and rendering thumbnails. `nautilus-rs` keeps that lightweight workflow (~55–58 MiB PSS on Wayland) while integrating workflows developers normally have to leave the file manager for:

| Capability | Typical File Managers | `nautilus-rs` |
| :--- | :--- | :--- |
| **Rendering Stack** | CPU / GTK widget trees | **GPUI** GPU-accelerated virtualized Grid & List views (Wayland / X11) |
| **Password-Locked Vaults** | Usually missing or external scripts | Built-in **Argon2id + XChaCha20-Poly1305** chunked `.nautilus-vault.nlk` encryption + `chmod 000` (terminal-enforced) + **Session Auto-Relock** |
| **Git Status & Operations** | External plugins or Git-ignorant | Clean **`+N` ahead** (light green) & **`-N` behind** (light pinkish red) commit indicators on folders & headerbar, per-file `M`/`+`/`?` badges, **4-tab Git Center** (`Changes & Commit`, `History` + `Inspect` + `Revert`, `Branches & Remotes`, `Stash & Backups`) |
| **Repo Backups** | Manual CLI tarball / bundle | 1-click **`.bundle`** (full Git history) & **`.tar.gz`** snapshots saved into `~/Backups/nautilus-git/<repo>/` |
| **Undo / Redo** | Often incomplete or absent | Symmetric **`Ctrl+Z` / `Ctrl+Shift+Z`** stack across Copy, Cut/Move, Drag & Drop Move, New Folder, Rename, and Trash |
| **Cut / Copy Visuals** | Subtle or no item cue | Dimmed `opacity` + **`Cut`** badge, highlighted **`Copied`** badge, and floating bottom-left clipboard action bar (`Move Here` / `Paste Here` / `Clear`) |
| **Type-to-Search** | Hijacks headerbar focus | Non-intrusive **bottom-right Type-to-Search HUD** with live result count and **`Current` / `Everywhere`** scope switch |
| **Portal Integration** | Separate desktop chooser | Built-in `--chooser` / `--save` / `--select-folder` & `--portal-daemon` (`org.freedesktop.impl.portal.FileChooser`) |

### Standout Features in Detail

1. **Terminal-Enforced Password-Locked Folders & Auto Re-Lock**
   - Right-click any folder (or run `nautilus-rs lock <dir>`) to pack and encrypt its contents with **Argon2id** key derivation + **XChaCha20-Poly1305** into `.nautilus-vault.nlk`, stripping plaintext and locking permissions (`0o000`) so even `cd` / `ls` / `cat` in a terminal fail with `Permission denied`.
   - With **Auto re-lock** enabled (on by default when unlocking), closing the window or navigating all tabs out of the unlocked vault automatically re-locks the folder using a zeroized in-memory secret (`Zeroizing<String>`), while an in-view banner offers 1-click **Lock Now** and **Remove Lock**.

2. **Full Git Center, Unpushed Commit Warnings & Snapshots**
   - **Folder & Headerbar Badges**: Immediately see clean bottom-right commit deltas on Git folders and in the `⎇ <branch>` headerbar pill (**`+N`** ahead/unpushed in light green, **`-N`** behind/to-pull in light pinkish red), plus uncommitted counts and per-file **`M`** / **`+`** / **`?`** status badges inside open repos.
   - **Direct Context-Menu & Popover Actions**: `Git Center...`, `Git Sync (Pull & Push)`, `Git Push`, `Git Pull`, `Git Fetch`, `Git Backup (.bundle)`, and `Initialize Git Repository` on plain folders.
   - **Interactive 4-Tab Git Center Modal**:
     - **Changes & Commit**: Stage / Unstage / Stage All / Unstage All / Discard per-file changes, inspect inline diffs, and **Commit** or **Commit & Push**.
     - **History**: Browse recent commits with **`Unpushed`** markers, inspect commit diffs, and **Revert** commits safely.
     - **Branches & Remotes**: Switch, create, merge, or delete local branches, create lightweight tags, and inspect/set the `origin` remote URL.
     - **Stash & Backups**: Push (named), Apply, Pop, or Drop stashes, and create standalone Git **`.bundle`** or **`.tar.gz`** backups with 1-click access to the backups folder.

3. **Full Undo / Redo & Clear Cut/Copy Feedback**
   - Undo (`Ctrl+Z`) and Redo (`Ctrl+Shift+Z`) reverse Copy, Cut/Move, Drag-and-Drop Move, New Folder, Rename, and Move-to-Trash operations cleanly across tabs.
   - Cut items visually dim with a **`Cut`** pill, Copied items display a **`Copied`** pill, and a bottom-left clipboard pill lets you trigger **`Move Here`**, **`Paste Here`**, or **`Clear`** directly from any destination folder.

4. **Floating Bottom-Right Type-to-Search & Quick Preview**
   - Start typing in any directory to filter in place via a compact bottom-right HUD pill (`Current` folder or multi-threaded recursive `Everywhere`) without jarring layout shifts.
   - Press `Space` on text, code, images, SVG, or folders for instant modal **Quick Preview** (`Enter` opens, `Esc` dismisses).

---

## Features

- **120 FPS GPU UI via GPUI**: Virtualized `uniform_list` grid & list views (`Small` → `Extra Large` zoom), smooth marquee selection, and dynamic XDG/GTK4 color theming with palette-tinted vector folder icons.
- **Pure-Rust Core (`nautilus-core`)**:
  - Multi-threaded directory scanning & `C.UTF-8` natural sorting (`AI-VAPT` → `Videos` → `backups` → `zed_src`).
  - Parallel Type-to-Search (compact bottom-right search box with **Current** / **Everywhere** toggles & result count) plus full `Ctrl+F` search bar.
  - Pure-Rust archive creation & extraction (`zip` with **AES-256 encryption**, `tar.gz`, `tar.xz`, `tar.zst`).
  - **Password-Locked Folders with Session Auto-Relock**: Encrypts folder contents via **Argon2id + XChaCha20-Poly1305** into `.nautilus-vault.nlk`, tags with `user.nautilus.locked` xattr, and sets `chmod 000` so terminal access (`cd`, `ls`, `cat`) is also blocked. Unlocking keeps an in-memory session (`Auto re-lock` enabled by default) that automatically re-encrypts & locks the folder when you leave it or close Files — or via 1-click **Lock Now**.
  - **Git Repository Detection & Inspector**: Detects `.git` repositories without shelling out to `git`, displays folder branch badges, `git` tags, headerbar `⎇ <branch>` popover details, and a **Git Repository** section in Properties.
- **Quick Preview Modal** (`Space` or right-click → **Preview**): Previews images (`Fit` / `100%`), line-numbered source/text files (up to 128 KB), archive contents, and binary metadata with `<` / `>` navigation.
- **Drag & Drop**: Drag selected files/folders onto folders, breadcrumb pathbar segments, or sidebar Home/Bookmarks, plus external file drops via `ExternalPaths`.
- **File Chooser / File Saver & Desktop Portal** (`nautilus-xdg` / `nautilus-app`): Supports `--chooser`, `--multiple`, `--select-folder`, `--save <NAME>`, and `--portal-daemon` implementing `org.freedesktop.impl.portal.FileChooser` over `zbus`.
- **Universal Open in Terminal**: Available in background, item, and sidebar context menus (`$TERMINAL` or auto-detected terminal emulator).

---

## Repository Layout

```text
nautilus-rs/
├── Cargo.toml                  # Workspace manifest & shared dependency versions
├── Cargo.lock                  # Locked dependency graph
├── LICENSE                     # GPL-3.0-or-later license
├── README.md
├── docs/
│   ├── ARCHITECTURE.md         # Crate responsibilities, memory breakdown & vault design
│   └── KEYBINDINGS.md          # Keyboard shortcuts, CLI subcommands & portal flags
├── packaging/
│   ├── nautilusrs.portal
│   ├── org.gnome.NautilusRs.desktop
│   ├── org.gnome.NautilusRs.service
│   └── org.freedesktop.impl.portal.desktop.nautilusrs.service
├── scripts/
│   ├── install.sh              # Build & install user .desktop, D-Bus services & default MIME
│   └── install-portal.sh       # Optional sudo installer for /usr/share/xdg-desktop-portal/portals
└── crates/
    ├── nautilus-core/          # Entries, sorting, dir scanner/watcher, ops/undo, search, archives, Git engine, vault locker
    ├── nautilus-xdg/           # GTK4/XDG theme parser, Adwaita/Tela icon lookup, desktop apps, Trash, D-Bus & Portal
    ├── nautilus-thumbs/        # Bounded 32 MiB LRU async image thumbnailer
    ├── nautilus-ui/            # GPUI views, sidebar, headerbar, Git Center & modals, preview, context menus & drag/drop
    └── nautilus-app/           # Binary entry point, hardware Vulkan ICD selector, CLI & portal daemon
```

---

## Building & Installing

### Prerequisites
- Rust toolchain (`edition = "2024"`, Rust ≥ 1.85)
- Wayland or X11 display server with Vulkan or OpenGL driver (Mesa / RADV / etc.)
- `xdg-utils` (optional, for registering default `inode/directory` handler)

> **Note on GPUI source**: By default, `Cargo.toml` pulls `gpui` and `gpui_platform` from `zed-industries/zed` (or a local checkout via `.cargo/config.toml`). See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for local Zed override setup.

### Build & Run
```bash
cargo build --release --bin nautilus-rs
./target/release/nautilus-rs
```

### Install as Default File Manager (User-Local)
```bash
./scripts/install.sh
```
This installs `nautilus-rs` desktop and D-Bus service files into `~/.local/share/` and registers `org.gnome.NautilusRs.desktop` for `inode/directory`.

To also enable `nautilus-rs` as your system `org.freedesktop.impl.portal.FileChooser` backend on Hyprland/wlroots/GNOME:
```bash
./scripts/install-portal.sh
```

### Run Tests & Lint
```bash
cargo clippy --no-deps --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## License

Licensed under the [GPL-3.0-or-later](LICENSE) license.

---

Made By c1ph3r
