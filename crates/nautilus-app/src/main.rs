use gpui::{
    App, AsyncApp, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, prelude::*, px, size,
};
use gpui_platform::application;
use nautilus_core::{is_folder_locked, lock_folder, unlock_folder};
use nautilus_ui::{ChooserConfig, NautilusWindow, XdgIconAssets, register_keybindings};
use nautilus_xdg::{
    FileManagerRequest, IconIndex, PortalChooserKind, PortalChooserRequest, ThemePalette,
    start_file_manager1_service, start_portal_file_chooser_service,
};
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

fn prefer_hardware_vulkan_icd() {
    if std::env::var_os("VK_DRIVER_FILES").is_none() && std::env::var_os("VK_ICD_FILENAMES").is_none()
    {
        const RADEON_ICD: &str = "/usr/share/vulkan/icd.d/radeon_icd.json";
        if Path::new(RADEON_ICD).exists() {
            // SAFETY: Called synchronously at startup on the main thread before spawning
            // any background threads or initializing WGPU/Vulkan.
            unsafe {
                std::env::set_var("VK_DRIVER_FILES", RADEON_ICD);
                std::env::set_var("VK_ICD_FILENAMES", RADEON_ICD);
            }
        }
    }
}

fn main() -> ExitCode {
    prefer_hardware_vulkan_icd();
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,fontdb=error"),
    )
    .init();

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd) = raw_args.first().map(String::as_str) {
        match cmd {
            "lock" => return run_cli_lock(raw_args.get(1).map(String::as_str)),
            "unlock" => return run_cli_unlock(raw_args.get(1).map(String::as_str)),
            "status" => return run_cli_status(raw_args.get(1).map(String::as_str)),
            "-h" | "--help" => {
                println!(
                    "nautilus-rs — Pure-Rust GPUI File Manager\n\n\
                     USAGE:\n  \
                       nautilus-rs [PATH...]\n  \
                       nautilus-rs --chooser [PATH]\n  \
                       nautilus-rs --multiple [PATH]\n  \
                       nautilus-rs --select-folder [PATH]\n  \
                       nautilus-rs --save <FILENAME> [DIR]\n  \
                       nautilus-rs --portal-daemon\n  \
                       nautilus-rs lock <FOLDER>\n  \
                       nautilus-rs unlock <FOLDER>\n  \
                       nautilus-rs status <FOLDER>"
                );
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
    }

    let mut is_chooser = false;
    let mut is_multiple = false;
    let mut is_select_folder = false;
    let mut save_name: Option<String> = None;
    let mut portal_daemon = false;
    let mut initial_paths: Vec<PathBuf> = Vec::new();

    let mut idx = 0;
    while idx < raw_args.len() {
        let arg = &raw_args[idx];
        match arg.as_str() {
            "--chooser" => is_chooser = true,
            "--multiple" => {
                is_chooser = true;
                is_multiple = true;
            }
            "--select-folder" => {
                is_chooser = true;
                is_select_folder = true;
            }
            "--save" => {
                is_chooser = true;
                if let Some(next) = raw_args.get(idx + 1)
                    && !next.starts_with('-')
                {
                    save_name = Some(next.clone());
                    idx += 1;
                } else {
                    save_name = Some("Untitled".to_string());
                }
            }
            "--portal-daemon" => portal_daemon = true,
            "--new-window" => {}
            s if s.starts_with('-') => {
                log::warn!("Ignoring unknown CLI flag: {s}");
            }
            s => {
                let raw = s
                    .strip_prefix("file://localhost")
                    .or_else(|| s.strip_prefix("file://"))
                    .unwrap_or(s);
                let pb = decode_cli_path(raw);
                initial_paths.push(pb.canonicalize().unwrap_or(pb));
            }
        }
        idx += 1;
    }

    let cli_chooser = if is_chooser {
        let (kind, title, accept_label, init_name) = if let Some(name) = save_name {
            (
                PortalChooserKind::SaveFile,
                "Save File".to_string(),
                "Save".to_string(),
                name,
            )
        } else if is_select_folder {
            (
                PortalChooserKind::SelectFolder,
                "Select Folder".to_string(),
                "Select".to_string(),
                String::new(),
            )
        } else if is_multiple {
            (
                PortalChooserKind::OpenFiles,
                "Open Files".to_string(),
                "Open".to_string(),
                String::new(),
            )
        } else {
            (
                PortalChooserKind::OpenFile,
                "Open File".to_string(),
                "Open".to_string(),
                String::new(),
            )
        };
        Some((
            ChooserConfig {
                kind,
                title,
                accept_label,
                filters: Vec::new(),
                active_filter_idx: 0,
                response_tx: None,
                print_stdout_on_done: true,
            },
            init_name,
        ))
    } else {
        None
    };

    let theme = ThemePalette::load_from_xdg();
    let icon_index = Arc::new(RwLock::new(IconIndex::build(theme.icon_theme.as_str())));
    let assets = Arc::new(XdgIconAssets::new(icon_index.clone()));

    let (dbus_tx, dbus_rx) = async_channel::unbounded::<FileManagerRequest>();
    let (portal_tx, portal_rx) = async_channel::unbounded::<PortalChooserRequest>();
    std::thread::Builder::new()
        .name("nautilus-dbus".to_string())
        .spawn(move || {
            smol::block_on(async move {
                let _fm = start_file_manager1_service(dbus_tx).await.ok();
                let _portal = start_portal_file_chooser_service(portal_tx).await.ok();
                if _fm.is_some() || _portal.is_some() {
                    std::future::pending::<()>().await;
                }
            });
        })
        .ok();

    let assets_clone = assets.clone();
    let mut app = application().with_assets(AssetWrapper(assets));
    if portal_daemon {
        app = app.with_quit_mode(QuitMode::Explicit);
    }

    app.run(move |cx: &mut App| {
        register_keybindings(cx);

        // Listen for incoming org.freedesktop.impl.portal.FileChooser requests
        {
            let theme = theme.clone();
            let icon_index = icon_index.clone();
            let assets = assets_clone.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                while let Ok(req) = portal_rx.recv().await {
                    let theme = theme.clone();
                    let icon_index = icon_index.clone();
                    let assets = assets.clone();
                    cx.update(|cx| {
                        open_portal_chooser_window(req, theme, icon_index, assets, cx);
                    });
                }
            })
            .detach();
        }

        if !portal_daemon {
            if let Some((cfg, init_name)) = cli_chooser {
                let title = cfg.title.clone();
                let bounds = Bounds::centered(None, size(px(1080.0), px(640.0)), cx);
                if let Err(err) = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(px(640.0), px(420.0))),
                        window_decorations: Some(WindowDecorations::Client),
                        app_id: Some("org.gnome.NautilusRs.Chooser".to_string()),
                        titlebar: Some(TitlebarOptions {
                            title: Some(title.into()),
                            appears_transparent: true,
                            traffic_light_position: None,
                        }),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let theme = theme.clone();
                        let icon_index = icon_index.clone();
                        let assets = assets_clone.clone();
                        let paths = initial_paths.clone();
                        let cfg = cfg.clone();
                        let init_name = init_name.clone();
                        cx.new(|cx| {
                            NautilusWindow::new(
                                paths,
                                theme,
                                icon_index,
                                assets,
                                None,
                                Some((cfg, init_name)),
                                window,
                                cx,
                            )
                        })
                    },
                ) {
                    log::error!("Failed to open GPUI chooser window: {err}");
                }
            } else {
                let bounds = Bounds::centered(None, size(px(1220.0), px(780.0)), cx);
                if let Err(err) = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(px(640.0), px(420.0))),
                        window_decorations: Some(WindowDecorations::Client),
                        app_id: Some("org.gnome.NautilusRs".to_string()),
                        titlebar: Some(TitlebarOptions {
                            title: Some("Files".into()),
                            appears_transparent: true,
                            traffic_light_position: None,
                        }),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let theme = theme.clone();
                        let icon_index = icon_index.clone();
                        let assets = assets_clone.clone();
                        let paths = initial_paths.clone();
                        let dbus_rx = dbus_rx.clone();
                        cx.new(|cx| {
                            NautilusWindow::new(
                                paths,
                                theme,
                                icon_index,
                                assets,
                                Some(dbus_rx),
                                None,
                                window,
                                cx,
                            )
                        })
                    },
                ) {
                    log::error!("Failed to open GPUI window: {err}");
                }
            }

            cx.activate(true);
        }
    });

    ExitCode::SUCCESS
}

fn decode_cli_path(raw: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

fn open_portal_chooser_window(
    req: PortalChooserRequest,
    theme: ThemePalette,
    icon_index: Arc<RwLock<IconIndex>>,
    assets: Arc<XdgIconAssets>,
    cx: &mut App,
) {
    let title = if req.title.is_empty() {
        match req.kind {
            PortalChooserKind::SaveFile => "Save File".to_string(),
            PortalChooserKind::SelectFolder => "Select Folder".to_string(),
            PortalChooserKind::OpenFiles => "Open Files".to_string(),
            PortalChooserKind::OpenFile => "Open File".to_string(),
        }
    } else {
        req.title.clone()
    };

    let accept_label = if req.accept_label.is_empty() {
        match req.kind {
            PortalChooserKind::SaveFile => "Save".to_string(),
            PortalChooserKind::SelectFolder => "Select".to_string(),
            _ => "Open".to_string(),
        }
    } else {
        req.accept_label.clone()
    };

    let init_paths = req.current_dir.clone().into_iter().collect::<Vec<_>>();
    let init_name = req.current_name.clone();
    let cfg = ChooserConfig {
        kind: req.kind,
        title: title.clone(),
        accept_label,
        filters: req.filters,
        active_filter_idx: 0,
        response_tx: Some(req.response_tx),
        print_stdout_on_done: false,
    };

    let bounds = Bounds::centered(None, size(px(1080.0), px(640.0)), cx);
    let _ = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(640.0), px(420.0))),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("org.gnome.NautilusRs.Chooser".to_string()),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            ..Default::default()
        },
        move |window, cx| {
            let theme = theme.clone();
            let icon_index = icon_index.clone();
            let assets = assets.clone();
            let init_paths = init_paths.clone();
            let cfg = cfg.clone();
            let init_name = init_name.clone();
            cx.new(|cx| {
                NautilusWindow::new(
                    init_paths,
                    theme,
                    icon_index,
                    assets,
                    None,
                    Some((cfg, init_name)),
                    window,
                    cx,
                )
            })
        },
    );
    cx.activate(true);
}

fn run_cli_lock(target: Option<&str>) -> ExitCode {
    let Some(path_str) = target else {
        eprintln!("Usage: nautilus-rs lock <FOLDER>");
        return ExitCode::FAILURE;
    };
    let path = PathBuf::from(path_str);
    let pw = match rpassword::prompt_password("Enter password to lock folder: ") {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to read password: {e}");
            return ExitCode::FAILURE;
        }
    };
    let pw_confirm = match rpassword::prompt_password("Confirm password: ") {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to read password confirmation: {e}");
            return ExitCode::FAILURE;
        }
    };
    if pw != pw_confirm {
        eprintln!("Passwords do not match.");
        return ExitCode::FAILURE;
    }
    match lock_folder(&path, &pw) {
        Ok(()) => {
            println!("Locked and encrypted {:?}", path);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Lock failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_cli_unlock(target: Option<&str>) -> ExitCode {
    let Some(path_str) = target else {
        eprintln!("Usage: nautilus-rs unlock <FOLDER>");
        return ExitCode::FAILURE;
    };
    let path = PathBuf::from(path_str);
    let pw = match rpassword::prompt_password("Enter password to unlock folder: ") {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to read password: {e}");
            return ExitCode::FAILURE;
        }
    };
    match unlock_folder(&path, &pw) {
        Ok(()) => {
            println!("Unlocked {:?}", path);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Unlock failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_cli_status(target: Option<&str>) -> ExitCode {
    let Some(path_str) = target else {
        eprintln!("Usage: nautilus-rs status <FOLDER>");
        return ExitCode::FAILURE;
    };
    let path = PathBuf::from(path_str);
    if is_folder_locked(&path) {
        println!("{:?}: LOCKED", path);
    } else {
        println!("{:?}: unlocked", path);
    }
    ExitCode::SUCCESS
}

struct AssetWrapper(Arc<XdgIconAssets>);

impl gpui::AssetSource for AssetWrapper {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        self.0.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<gpui::SharedString>> {
        self.0.list(path)
    }
}
