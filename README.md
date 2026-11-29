# nautilus-rs

A fast, pure-Rust GNOME Files (Nautilus 51.1) remake built on Zed's **GPUI** GPU-accelerated rendering stack (Wayland / X11) with a Libadwaita-inspired borderless aesthetic, encrypted password-locked folders, pure-Rust Git inspection, drag & drop, Quick Preview, and XDG FileChooser portal integration.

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
    ├── nautilus-core/          # Entries, sorting, dir scanner/watcher, search, archives, Git, folder locker
    ├── nautilus-xdg/           # GTK4/XDG theme parser, Adwaita/Tela icon lookup, desktop apps, Trash, D-Bus & Portal
    ├── nautilus-thumbs/        # Bounded 32 MiB LRU async image thumbnailer
    ├── nautilus-ui/            # GPUI views, sidebar, headerbar, modals, preview, context menus & drag/drop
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
