//! What the window keeps track of between frames.

use crate::core::accounts::{self, Account};
use crate::core::s3::{Entry, GrantInfo, ObjectProps, VersionInfo};
use crate::core::sync::{Action, SyncDirection};
use crate::core::transfer::Group;
use eframe::egui;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SortColumn {
    Name,
    Size,
    Modified,
    Kind,
}

/// Something ⌘Z can take back.
pub(super) enum UndoOp {
    /// Items moved to the trash: (original key, key in the trash).
    Trash { bucket: String, items: Vec<(String, String)> },
    /// Items moved or renamed: (from, to).
    Move { src_bucket: String, dst_bucket: String, items: Vec<(String, String)> },
    /// Copies made (removing them puts them in the trash).
    Copy { bucket: String, keys: Vec<String> },
    NewFolder { bucket: String, key: String },
}

impl UndoOp {
    pub(super) fn label(&self) -> &'static str {
        match self {
            UndoOp::Trash { .. } => tr!("Undo Move to Trash", "Desfazer Mover para a Lixeira"),
            UndoOp::Move { .. } => tr!("Undo Move", "Desfazer Mover"),
            UndoOp::Copy { .. } => tr!("Undo Copy", "Desfazer Copiar"),
            UndoOp::NewFolder { .. } => tr!("Undo New Folder", "Desfazer Nova pasta"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ViewMode {
    #[default]
    List,
    Icons,
    Gallery,
}

pub(super) enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

/// What a click, double-click or right-click on an item asks for.
pub(super) enum ItemAction {
    Open(usize),
    Click(usize, egui::Modifiers),
    Menu(usize),
    Rename(usize),
    /// Started dragging this item (and the rest of the selection).
    Drag(usize),
    /// Items dropped on this folder.
    DropOn(usize, Arc<DragItems>),
}

/// What is being dragged inside the window.
pub(super) struct DragItems {
    pub(super) bucket: String,
    pub(super) keys: Vec<String>,
}

/// The list of a folder that was left. Where it is comes along, so everything
/// drawn from it stays consistent.
pub(super) struct HeldList {
    pub(super) bucket: Option<String>,
    pub(super) prefix: String,
    pub(super) filter: String,
    pub(super) searched: String,
    pub(super) entries: Vec<Entry>,
    pub(super) view: Vec<usize>,
    pub(super) next_page: Option<String>,
    pub(super) stale: bool,
    pub(super) selected: HashSet<String>,
    pub(super) cursor: Option<usize>,
    pub(super) scroll_to: Option<usize>,
    pub(super) list_error: Option<String>,
    pub(super) scroll: (ViewMode, f32),
    pub(super) since: Instant,
}

/// A tab that is not in front. The tab in front keeps its state in `App`.
pub(super) struct TabState {
    pub(super) bucket: Option<String>,
    pub(super) versioning: Option<String>,
    pub(super) prefix: String,
    pub(super) entries: Vec<Entry>,
    pub(super) next_page: Option<String>,
    pub(super) stale: bool,
    pub(super) filter: String,
    pub(super) sort: (SortColumn, bool),
    pub(super) selected: HashSet<String>,
    pub(super) cursor: Option<usize>,
    pub(super) back: Vec<(String, String)>,
    pub(super) forward: Vec<(String, String)>,
    pub(super) view_mode: ViewMode,
    pub(super) search_scope: SearchScope,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SearchScope {
    /// Filter what is in the open folder, as you type.
    Folder,
    /// The open folder and everything under it.
    Subfolders,
    /// The whole bucket.
    Bucket,
}

pub(super) struct Clip {
    pub(super) bucket: String,
    pub(super) keys: Vec<String>,
    pub(super) cut: bool,
}

pub(super) enum ConfirmAction {
    /// Forget an account (by id) in this app; nothing changes on the server.
    RemoveAccount(String),
    /// Let an account (by id) change what is on the server.
    EnableEditing(String),
    DeleteKeys { bucket: String, keys: Vec<String> },
    EmptyTrash(String),
    DeleteBucket(String),
    DeleteVersion { bucket: String, key: String, version: String },
    RunSync,
    /// Cancel the unfinished transfers, or only those of a group.
    CancelTransfers(Option<Group>),
}

pub(super) struct Confirm {
    pub(super) title: String,
    pub(super) text: String,
    pub(super) button: String,
    pub(super) action: ConfirmAction,
}

pub(super) enum InputAction {
    NewFolder,
    NewBucket,
}

pub(super) struct Input {
    pub(super) title: String,
    pub(super) message: String,
    pub(super) value: String,
    pub(super) button: String,
    pub(super) action: InputAction,
    pub(super) focus: bool,
}

pub(super) struct Rename {
    pub(super) key: String,
    pub(super) is_dir: bool,
    pub(super) text: String,
    pub(super) focus: bool,
}

pub(super) struct AccountsSheet {
    pub(super) list: Vec<Account>,
    pub(super) selected: usize,
    pub(super) show_secret: bool,
    pub(super) testing: bool,
    pub(super) test_result: Option<std::result::Result<String, String>>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum InfoTab {
    General,
    Metadata,
    Access,
    Versions,
}

pub(super) struct Inspector {
    pub(super) key: Option<String>,
    pub(super) pending: Option<(String, Instant)>,
    pub(super) tab: InfoTab,
    pub(super) props: Option<ObjectProps>,
    pub(super) edit: ObjectProps,
    pub(super) acl: Option<(String, Vec<GrantInfo>)>,
    pub(super) acl_loading: bool,
    pub(super) versions: Option<Vec<VersionInfo>>,
    pub(super) versions_loading: bool,
    pub(super) error: Option<String>,
}

impl Inspector {
    pub(super) fn new() -> Self {
        Inspector {
            key: None,
            pending: None,
            tab: InfoTab::General,
            props: None,
            edit: ObjectProps::default(),
            acl: None,
            acl_loading: false,
            versions: None,
            versions_loading: false,
            error: None,
        }
    }

    pub(super) fn reset_for(&mut self, key: Option<String>) {
        let tab = self.tab;
        *self = Inspector::new();
        self.tab = tab;
        self.key = key;
    }
}

pub(super) struct ShareSheet {
    pub(super) bucket: String,
    pub(super) key: String,
    pub(super) hours: u64,
    pub(super) url: Option<String>,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
}

pub(super) struct SyncSheet {
    pub(super) local: String,
    pub(super) direction: SyncDirection,
    pub(super) delete_extra: bool,
    pub(super) planning: bool,
    pub(super) plan: Option<Vec<Action>>,
    pub(super) error: Option<String>,
}

#[derive(Clone)]
pub(super) enum PreviewContent {
    Loading,
    Image(String),
    Text(String, bool),
    None(String),
}

pub(super) struct QuickLook {
    pub(super) key: String,
    pub(super) name: String,
    pub(super) size: u64,
    pub(super) content: PreviewContent,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct UiState {
    pub(super) last_account: Option<String>,
    /// The user disconnected: do not connect by itself on the next start.
    #[serde(default)]
    pub(super) disconnected: bool,
    #[serde(default)]
    pub(super) hide_sidebar: bool,
    #[serde(default)]
    pub(super) show_inspector: bool,
    #[serde(default)]
    pub(super) show_thumbnails: bool,
    #[serde(default)]
    pub(super) show_transfers: bool,
    /// 0 list, 1 icons, 2 gallery.
    #[serde(default)]
    pub(super) view: u8,
    /// A `Lang` code; `None` follows the system.
    #[serde(default)]
    pub(super) language: Option<String>,
}

pub(super) fn ui_state_path() -> PathBuf {
    accounts::config_dir().join("state.json")
}
