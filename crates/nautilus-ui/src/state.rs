use compact_str::CompactString;
use gpui::{Context, Pixels, Point, SharedString, UniformListScrollHandle, Window, div, prelude::*, px, rgb};
use nautilus_core::{
    ConflictPrompt, ConflictResponse, DirSnapshot, GitDashboardData, GitRepoInfo, SearchMatch,
    SortColumn, SortSpec,
};
use nautilus_xdg::{PortalChooserKind, PortalFilter};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use zeroize::Zeroizing;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Path(PathBuf),
    Recent,
    Starred,
    Network,
    Trash,
}

impl Location {
    pub fn title(&self, home: &std::path::Path) -> CompactString {
        match self {
            Self::Path(p) => {
                if p == home {
                    CompactString::const_new("Home")
                } else if p == std::path::Path::new("/") {
                    CompactString::const_new("/")
                } else {
                    p.file_name()
                        .map(|n| CompactString::from(n.to_string_lossy().as_ref()))
                        .unwrap_or_else(|| CompactString::from(p.to_string_lossy().as_ref()))
                }
            }
            Self::Recent => CompactString::const_new("Recent"),
            Self::Starred => CompactString::const_new("Starred"),
            Self::Network => CompactString::const_new("Network"),
            Self::Trash => CompactString::const_new("Trash"),
        }
    }

    pub fn as_path(&self) -> Option<&PathBuf> {
        match self {
            Self::Path(p) => Some(p),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Grid,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridZoom {
    Small,
    Medium,
    Large,
    ExtraLarge,
}

impl GridZoom {
    pub fn icon_px(self) -> f32 {
        match self {
            Self::Small => 48.0,
            Self::Medium => 64.0,
            Self::Large => 96.0,
            Self::ExtraLarge => 128.0,
        }
    }

    pub fn cell_size(self) -> (f32, f32) {
        match self {
            Self::Small => (88.0, 96.0),
            Self::Medium => (108.0, 114.0),
            Self::Large => (142.0, 148.0),
            Self::ExtraLarge => (176.0, 182.0),
        }
    }

    pub fn zoom_in(self) -> Self {
        match self {
            Self::Small => Self::Medium,
            Self::Medium => Self::Large,
            Self::Large | Self::ExtraLarge => Self::ExtraLarge,
        }
    }

    pub fn zoom_out(self) -> Self {
        match self {
            Self::Small | Self::Medium => Self::Small,
            Self::Large => Self::Medium,
            Self::ExtraLarge => Self::Large,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    CurrentFolder,
    Everywhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchMode {
    HeaderBar,
    TypeAhead,
}

pub struct TabState {
    pub id: u64,
    pub location: Location,
    pub history: Vec<Location>,
    pub history_scroll: Vec<f32>,
    pub history_selection: Vec<Vec<PathBuf>>,
    pub history_idx: usize,
    pub snapshot: DirSnapshot,
    pub sorted_indices: Vec<usize>,
    pub selected: HashSet<usize>,
    pub anchor_idx: Option<usize>,
    pub focused_idx: Option<usize>,
    pub scroll_handle: UniformListScrollHandle,
    pub is_loading: bool,
    pub error: Option<String>,
    pub scan_cancel: Option<Arc<AtomicBool>>,
    pub search_active: bool,
    pub search_mode: SearchMode,
    pub search_scope: SearchScope,
    pub search_query: String,
    pub search_results: Vec<SearchMatch>,
    pub is_searching: bool,
    pub search_cancel: Option<Arc<AtomicBool>>,
    pub git_info: Option<GitRepoInfo>,
}

impl TabState {
    pub fn new(id: u64, location: Location) -> Self {
        let initial_dir = location.as_path().cloned().unwrap_or_default();
        Self {
            id,
            history: vec![location.clone()],
            history_scroll: vec![0.0],
            history_selection: vec![Vec::new()],
            history_idx: 0,
            location,
            snapshot: DirSnapshot::empty(initial_dir),
            sorted_indices: Vec::new(),
            selected: HashSet::new(),
            anchor_idx: None,
            focused_idx: None,
            scroll_handle: UniformListScrollHandle::new(),
            is_loading: false,
            error: None,
            scan_cancel: None,
            search_active: false,
            search_mode: SearchMode::HeaderBar,
            search_scope: SearchScope::CurrentFolder,
            search_query: String::new(),
            search_results: Vec::new(),
            is_searching: false,
            search_cancel: None,
            git_info: None,
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.history_idx > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.history_idx + 1 < self.history.len()
    }

    pub fn recompute_sort(&mut self, sort: SortSpec, show_hidden: bool) {
        self.sorted_indices = self.snapshot.sorted_indices(sort, show_hidden);
        self.selected.clear();
        self.anchor_idx = None;
        self.focused_idx = None;
    }

    pub fn visible_count(&self) -> usize {
        if self.search_active && !self.search_query.trim().is_empty() {
            self.search_results.len()
        } else {
            self.sorted_indices.len()
        }
    }

    pub fn entry_at_display(&self, display_idx: usize) -> Option<&nautilus_core::FileEntry> {
        if self.search_active && !self.search_query.trim().is_empty() {
            self.search_results.get(display_idx).map(|m| &m.entry)
        } else {
            self.sorted_indices
                .get(display_idx)
                .and_then(|&raw_idx| self.snapshot.entries.get(raw_idx))
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClipboardState {
    pub paths: Vec<PathBuf>,
    pub is_cut: bool,
}

#[derive(Clone, Debug)]
pub enum ActivePopover {
    MainMenu,
    FolderMenu,
    SortMenu,
    GitDetails(GitRepoInfo),
    ContextMenu {
        position: Point<Pixels>,
        target_display_idx: Option<usize>,
        open_with_apps: Vec<(usize, String)>,
    },
    SidebarMenu {
        position: Point<Pixels>,
        path: Option<PathBuf>,
        location: Location,
        is_bookmark: bool,
    },
}

#[derive(Clone, Debug)]
pub enum PreviewContent {
    Image(PathBuf),
    Text {
        lines: Vec<String>,
        truncated: bool,
    },
    Archive {
        entries: Vec<(String, u64)>,
    },
    Binary {
        mime: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitModalTab {
    Changes,
    History,
    Branches,
    Backups,
}

#[derive(Clone, Debug)]
pub struct GitManagerState {
    pub repo_dir: PathBuf,
    pub active_tab: GitModalTab,
    pub dashboard: GitDashboardData,
    pub busy: bool,
    pub last_output: Option<String>,
    pub selected_diff_title: Option<String>,
    pub selected_diff: Option<String>,
}

#[derive(Clone, Debug)]
pub enum ActiveModal {
    NewFolder,
    Rename {
        path: PathBuf,
        original_name: String,
    },
    Compress {
        sources: Vec<PathBuf>,
    },
    ConfirmDelete {
        paths: Vec<PathBuf>,
    },
    Alert {
        title: String,
        message: String,
    },
    LockFolder {
        path: PathBuf,
        name: String,
    },
    UnlockFolder {
        path: PathBuf,
        name: String,
        open_after: bool,
        auto_relock: bool,
        unlocking: bool,
        error: Option<String>,
    },
    Preview {
        display_idx: usize,
        path: PathBuf,
        name: String,
        size: u64,
        modified_secs: i64,
        content: PreviewContent,
        zoom_actual: bool,
    },
    Properties {
        path: PathBuf,
        name: String,
        mime: String,
        is_dir: bool,
        is_locked: bool,
        size_bytes: Option<u64>,
        free_bytes: Option<u64>,
        item_count: Option<usize>,
        mode: u32,
        modified_secs: i64,
        created_secs: i64,
        git_info: Option<GitRepoInfo>,
        show_permissions: bool,
    },
    Conflict {
        prompt: ConflictPrompt,
        responder: async_channel::Sender<ConflictResponse>,
        apply_to_all: bool,
    },
    GitManager(Box<GitManagerState>),
    Preferences,
    Shortcuts,
    About,
}

#[derive(Clone, Debug)]
pub struct DragSelectState {
    pub origin: Point<Pixels>,
    pub current: Point<Pixels>,
}

#[derive(Clone, Debug)]
pub struct ToastNotice {
    pub message: String,
    pub can_undo: bool,
}

#[derive(Clone)]
pub struct VaultSession {
    pub password: Zeroizing<String>,
    pub name: String,
    pub entered: bool,
}

#[derive(Clone, Debug)]
pub struct PreferencesState {
    pub sort: SortSpec,
    pub show_hidden: bool,
    pub view_mode: ViewMode,
    pub grid_zoom: GridZoom,
    pub sidebar_visible: bool,
    pub confirm_trash_empty: bool,
    pub custom_folder_color: Option<u32>,
}

impl Default for PreferencesState {
    fn default() -> Self {
        Self {
            sort: SortSpec {
                column: SortColumn::Name,
                ascending: true,
                folders_first: true,
            },
            show_hidden: false,
            view_mode: ViewMode::Grid,
            grid_zoom: GridZoom::Medium,
            sidebar_visible: true,
            confirm_trash_empty: true,
            custom_folder_color: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DraggedEntries {
    pub paths: Arc<[PathBuf]>,
    pub label: SharedString,
    pub count: usize,
    pub icon_asset: Option<SharedString>,
}

pub struct DragChip {
    pub label: SharedString,
    pub count: usize,
    pub icon_asset: Option<SharedString>,
    pub bg: u32,
    pub fg: u32,
    pub accent: u32,
    pub accent_fg: u32,
}

impl gpui::Render for DragChip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(rgb(self.bg))
            .shadow_lg()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .when_some(self.icon_asset.clone(), |el, asset| {
                el.child(
                    gpui::img(asset)
                        .size(px(18.0))
                        .object_fit(gpui::ObjectFit::Contain),
                )
            })
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(self.fg))
                    .child(self.label.clone()),
            )
            .when(self.count > 1, |el| {
                el.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(rgb(self.accent))
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(self.accent_fg))
                        .child(self.count.to_string()),
                )
            })
    }
}

#[derive(Clone, Debug)]
pub struct ChooserConfig {
    pub kind: PortalChooserKind,
    pub title: String,
    pub accept_label: String,
    pub filters: Vec<PortalFilter>,
    pub active_filter_idx: usize,
    pub response_tx: Option<async_channel::Sender<Option<Vec<PathBuf>>>>,
    pub print_stdout_on_done: bool,
}

pub fn viewport_cols(width: Pixels, cell_w: f32) -> usize {
    let usable = (f32::from(width) - 24.0).max(cell_w);
    ((usable / (cell_w + 6.0)).floor() as usize).max(1)
}

pub fn row_height_for(zoom: GridZoom) -> Pixels {
    px(zoom.cell_size().1 + 6.0)
}
