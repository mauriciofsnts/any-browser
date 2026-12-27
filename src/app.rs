//! The main window, laid out like the macOS Finder: a unified toolbar, a
//! sidebar with accounts and buckets, the list view, an inspector on the right,
//! a path bar at the bottom, sheets for dialogs and HUD-style notifications.

use crate::accounts::{self, Account, AccountKind};
use crate::s3::{BucketInfo, Entry, GrantInfo, ObjectProps, Pages, Session, VersionInfo};
use crate::sync::{self, Action, ActionKind, SyncDirection};
use crate::theme::{self, Palette, icon};
use crate::transfer::{self, Direction, Manager, Status};
use crate::trash;
use anyhow::Result;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Event, FontId, Key, Layout, Margin, Rect, RichText,
    Sense, Stroke, Ui, pos2, vec2,
};
use egui_extras::{Column, TableBuilder};
use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const PREVIEW_TEXT_MAX: u64 = 256 * 1024;
const PREVIEW_IMAGE_MAX: u64 = 24 * 1024 * 1024;
/// A deep search stops after this many results or pages, until asked to go on.
const SEARCH_LIMIT: usize = 2000;
const SEARCH_PAGES: usize = 50;
/// Keys in a page of a listing (the most S3 sends per request).
const PAGE_SIZE: usize = 1000;
/// Load the next page when this few rows are left below the visible ones.
const LOAD_AHEAD: usize = 200;
/// Lists longer than this are not fetched again after every change.
const AUTO_REFRESH_MAX: usize = 10 * PAGE_SIZE;
/// Images up to this size get a thumbnail in the icon and gallery views.
const THUMB_MAX: u64 = 16 * 1024 * 1024;
const THUMB_PX: u32 = 256;
const THUMB_DOWNLOADS: usize = 4;
/// Height of the connection test result before it scrolls.
const TEST_RESULT_MAX: f32 = 72.0;

// ---------------------------------------------------------------------------
// Messages from background tasks

enum Msg {
    Buckets(u64, Result<Vec<BucketInfo>>),
    /// `next`: where to continue, if there is more.
    ListPage { generation: u64, entries: Vec<Entry>, next: Option<String> },
    ListDone { generation: u64, result: Result<()> },
    Job { result: Result<String>, refresh: bool, refresh_buckets: bool, undo: Option<UndoOp> },
    TransferFinished { bucket: String, key: String, open: Option<PathBuf>, failed: Option<String>, uploaded: bool },
    TestConnection(Result<usize>),
    Props { key: String, result: Result<ObjectProps> },
    Acl { key: String, result: Result<(String, Vec<GrantInfo>)> },
    Versions { key: String, result: Result<Vec<VersionInfo>> },
    Versioning { bucket: String, result: Result<String> },
    Presigned { key: String, result: Result<String> },
    SyncPlan(Result<Vec<Action>>),
    Preview { key: String, result: Result<(Vec<u8>, u64)> },
    Thumb { id: String, result: Result<egui::ColorImage> },
}

// ---------------------------------------------------------------------------
// State

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortColumn {
    Name,
    Size,
    Modified,
    Kind,
}

/// Something ⌘Z can take back.
enum UndoOp {
    /// Items moved to the trash: (original key, key in the trash).
    Trash { bucket: String, items: Vec<(String, String)> },
    /// Items moved or renamed: (from, to).
    Move { src_bucket: String, dst_bucket: String, items: Vec<(String, String)> },
    /// Copies made (removing them puts them in the trash).
    Copy { bucket: String, keys: Vec<String> },
    NewFolder { bucket: String, key: String },
}

impl UndoOp {
    fn label(&self) -> &'static str {
        match self {
            UndoOp::Trash { .. } => "Desfazer Mover para a Lixeira",
            UndoOp::Move { .. } => "Desfazer Mover",
            UndoOp::Copy { .. } => "Desfazer Copiar",
            UndoOp::NewFolder { .. } => "Desfazer Nova pasta",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ViewMode {
    #[default]
    List,
    Icons,
    Gallery,
}

enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

/// What a click, double-click or right-click on an item asks for.
enum ItemAction {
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
struct DragItems {
    bucket: String,
    keys: Vec<String>,
}

/// A tab that is not in front. The tab in front keeps its state in `App`.
struct TabState {
    bucket: Option<String>,
    versioning: Option<String>,
    prefix: String,
    entries: Vec<Entry>,
    next_page: Option<String>,
    stale: bool,
    filter: String,
    sort: (SortColumn, bool),
    selected: HashSet<String>,
    cursor: Option<usize>,
    back: Vec<(String, String)>,
    forward: Vec<(String, String)>,
    view_mode: ViewMode,
    search_scope: SearchScope,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchScope {
    /// Filter what is in the open folder, as you type.
    Folder,
    /// The open folder and everything under it.
    Subfolders,
    /// The whole bucket.
    Bucket,
}

struct Clip {
    bucket: String,
    keys: Vec<String>,
    cut: bool,
}

enum ConfirmAction {
    /// Forget an account (by id) in this app; nothing changes on the server.
    RemoveAccount(String),
    DeleteKeys { bucket: String, keys: Vec<String> },
    EmptyTrash(String),
    DeleteBucket(String),
    DeleteVersion { bucket: String, key: String, version: String },
    RunSync,
}

struct Confirm {
    title: String,
    text: String,
    button: String,
    action: ConfirmAction,
}

enum InputAction {
    NewFolder,
    NewBucket,
}

struct Input {
    title: String,
    message: String,
    value: String,
    button: String,
    action: InputAction,
    focus: bool,
}

struct Rename {
    key: String,
    is_dir: bool,
    text: String,
    focus: bool,
}

struct AccountsSheet {
    list: Vec<Account>,
    selected: usize,
    show_secret: bool,
    testing: bool,
    test_result: Option<std::result::Result<String, String>>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum InfoTab {
    General,
    Metadata,
    Access,
    Versions,
}

struct Inspector {
    key: Option<String>,
    pending: Option<(String, Instant)>,
    tab: InfoTab,
    props: Option<ObjectProps>,
    edit: ObjectProps,
    acl: Option<(String, Vec<GrantInfo>)>,
    acl_loading: bool,
    versions: Option<Vec<VersionInfo>>,
    versions_loading: bool,
    error: Option<String>,
}

impl Inspector {
    fn new() -> Self {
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

    fn reset_for(&mut self, key: Option<String>) {
        let tab = self.tab;
        *self = Inspector::new();
        self.tab = tab;
        self.key = key;
    }
}

struct ShareSheet {
    bucket: String,
    key: String,
    hours: u64,
    url: Option<String>,
    loading: bool,
    error: Option<String>,
}

struct SyncSheet {
    local: String,
    direction: SyncDirection,
    delete_extra: bool,
    planning: bool,
    plan: Option<Vec<Action>>,
    error: Option<String>,
}

#[derive(Clone)]
enum PreviewContent {
    Loading,
    Image(String),
    Text(String, bool),
    None(String),
}

struct QuickLook {
    key: String,
    name: String,
    size: u64,
    content: PreviewContent,
}

#[derive(Clone, Copy, PartialEq)]
enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    until: Instant,
    /// Shows a "Desfazer" button.
    undo: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct UiState {
    last_account: Option<String>,
    /// The user disconnected: do not connect by itself on the next start.
    #[serde(default)]
    disconnected: bool,
    #[serde(default)]
    hide_sidebar: bool,
    #[serde(default)]
    show_inspector: bool,
    #[serde(default)]
    hide_thumbnails: bool,
    /// 0 list, 1 icons, 2 gallery.
    #[serde(default)]
    view: u8,
}

fn ui_state_path() -> PathBuf {
    accounts::config_dir().join("state.json")
}

pub struct App {
    rt: tokio::runtime::Handle,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,

    accounts: Vec<Account>,
    account: Option<usize>,
    session: Option<Arc<Session>>,
    /// Id of the account last connected, offered when reconnecting.
    last_account: Option<String>,
    disconnected: bool,
    connection_error: Option<String>,

    buckets: Vec<BucketInfo>,
    buckets_loading: bool,
    buckets_generation: u64,
    bucket: Option<String>,
    bucket_filter: String,
    versioning: Option<String>,

    prefix: String,
    entries: Vec<Entry>,
    listing: bool,
    list_generation: u64,
    filter: String,
    sort: (SortColumn, bool),
    view: Vec<usize>,
    view_dirty: bool,
    selected: HashSet<String>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    scroll_to: Option<usize>,
    clip: Option<Clip>,
    back: Vec<(String, String)>,
    forward: Vec<(String, String)>,
    typeahead: (String, Instant),
    focus_search: bool,

    transfers: Arc<Manager>,
    refresh_pending: Option<Instant>,

    undo: Vec<UndoOp>,
    trash_seq: usize,
    search_scope: SearchScope,
    /// When to run the deep search for what is typed (debounce).
    search_due: Option<Instant>,
    /// Where the listing or search stopped, when there is more on the server.
    next_page: Option<String>,
    /// Loading more failed: wait for the user instead of trying every frame.
    more_failed: bool,
    /// Something changed, but the list is too long to fetch again by itself.
    stale: bool,
    /// An item to select that may be beyond the first page.
    reveal_key: Option<String>,
    list_task: Option<tokio::task::AbortHandle>,
    /// The query whose results are in `entries` (empty: a folder listing).
    searched: String,
    /// A refresh is running: the first page replaces the list instead of
    /// clearing it up front, so the list does not flash.
    replace_on_page: bool,

    view_mode: ViewMode,
    /// Items per row in the icon view (for the arrow keys).
    grid_cols: usize,
    /// Scroll position and height of the icon view in the last frame.
    grid_scroll: (f32, f32),
    thumbs: std::collections::HashMap<String, Thumb>,
    thumb_limit: Arc<tokio::sync::Semaphore>,
    /// Off: images show the icon of their type and are not downloaded for it.
    show_thumbnails: bool,
    /// The big preview in the gallery view, and the item waiting to load.
    gallery: Option<QuickLook>,
    gallery_pending: Option<(String, Instant)>,
    /// All tabs; the one in front is `None` here (its state is in `App`).
    tabs: Vec<Option<TabState>>,
    active_tab: usize,

    busy: usize,
    toasts: Vec<Toast>,

    show_sidebar: bool,
    show_inspector: bool,
    inspector: Inspector,
    rename: Option<Rename>,
    accounts_sheet: Option<AccountsSheet>,
    confirm: Option<Confirm>,
    input: Option<Input>,
    share: Option<ShareSheet>,
    sync: Option<SyncSheet>,
    quicklook: Option<QuickLook>,
    preview_counter: u64,
    demo: Option<Demo>,
}

/// Screenshot/demo mode for development, enabled only by environment
/// variables. It uses an in-memory account and never writes settings.
///
/// ANYBROWSER_DEMO=endpoint,access_key,secret  ANYBROWSER_DEMO_BUCKET=…
/// ANYBROWSER_DEMO_PREFIX=…  ANYBROWSER_DEMO_SELECT=name  ANYBROWSER_DEMO_SHOW=info|quicklook|accounts|confirm|share|transfers|menu
/// ANYBROWSER_THEME=dark|light  ANYBROWSER_SCREENSHOT=out.png
struct Demo {
    view: Option<String>,
    search: Option<String>,
    bucket: Option<String>,
    prefix: String,
    select: Option<String>,
    show: String,
    screenshot: Option<PathBuf>,
    step: u8,
    at: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, rt: tokio::runtime::Handle) -> Self {
        let ctx = cc.egui_ctx.clone();
        theme::install(&ctx);
        egui_extras::install_image_loaders(&ctx);
        let (tx, rx) = channel();

        let finish_tx = tx.clone();
        let finish_ctx = ctx.clone();
        // Demo runs keep the queue in memory only.
        let store = std::env::var("ANYBROWSER_DEMO")
            .is_err()
            .then(|| accounts::config_dir().join("transfers.json"));
        let transfers = Manager::new(
            rt.clone(),
            Arc::new(move |t: &transfer::Transfer| {
                let status = t.status();
                let _ = finish_tx.send(Msg::TransferFinished {
                    bucket: t.bucket.clone(),
                    key: t.key.clone(),
                    open: (t.open_after && status == Status::Done).then(|| t.local.clone()),
                    uploaded: t.direction == Direction::Upload && status == Status::Done,
                    failed: match status {
                        Status::Failed(e) => Some(e),
                        _ => None,
                    },
                });
                finish_ctx.request_repaint();
            }),
            store,
        );

        let (accounts, load_error) = match accounts::load() {
            Ok(a) => (a, None),
            Err(e) => (Vec::new(), Some(format!("Não foi possível ler as contas: {e:#}"))),
        };
        let state: UiState = std::fs::read_to_string(ui_state_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let mut app = App {
            rt,
            tx,
            rx,
            ctx,
            accounts,
            account: None,
            session: None,
            last_account: state.last_account.clone(),
            disconnected: state.disconnected,
            connection_error: None,
            buckets: Vec::new(),
            buckets_loading: false,
            buckets_generation: 0,
            bucket: None,
            bucket_filter: String::new(),
            versioning: None,
            prefix: String::new(),
            entries: Vec::new(),
            listing: false,
            list_generation: 0,
            filter: String::new(),
            sort: (SortColumn::Name, true),
            view: Vec::new(),
            view_dirty: true,
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            scroll_to: None,
            clip: None,
            back: Vec::new(),
            forward: Vec::new(),
            typeahead: (String::new(), Instant::now()),
            focus_search: false,
            transfers,
            refresh_pending: None,
            undo: Vec::new(),
            trash_seq: 0,
            search_scope: SearchScope::Folder,
            search_due: None,
            next_page: None,
            more_failed: false,
            stale: false,
            reveal_key: None,
            list_task: None,
            searched: String::new(),
            replace_on_page: false,
            view_mode: match state.view {
                1 => ViewMode::Icons,
                2 => ViewMode::Gallery,
                _ => ViewMode::List,
            },
            grid_cols: 1,
            grid_scroll: (0.0, 0.0),
            thumbs: std::collections::HashMap::new(),
            thumb_limit: Arc::new(tokio::sync::Semaphore::new(THUMB_DOWNLOADS)),
            show_thumbnails: !state.hide_thumbnails,
            gallery: None,
            gallery_pending: None,
            tabs: vec![None],
            active_tab: 0,
            busy: 0,
            toasts: Vec::new(),
            show_sidebar: !state.hide_sidebar,
            show_inspector: state.show_inspector,
            inspector: Inspector::new(),
            rename: None,
            accounts_sheet: None,
            confirm: None,
            input: None,
            share: None,
            sync: None,
            quicklook: None,
            preview_counter: 0,
            demo: None,
        };
        if let Ok(spec) = std::env::var("ANYBROWSER_DEMO") {
            let parts: Vec<&str> = spec.split(',').collect();
            if parts.len() == 3 {
                app.accounts = vec![Account {
                    id: "demo".into(),
                    name: "MinIO local".into(),
                    kind: AccountKind::Compatible,
                    endpoint: parts[0].into(),
                    region: "us-east-1".into(),
                    access_key: parts[1].into(),
                    secret: parts[2].into(),
                    path_style: true,
                    read_only: std::env::var("ANYBROWSER_DEMO_SHOW").is_ok_and(|s| s.contains("readonly")),
                    secret_plain: None,
                }];
                let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
                let show = env("ANYBROWSER_DEMO_SHOW").unwrap_or_default();
                app.show_inspector = show.contains("info");
                app.show_sidebar = true;
                app.demo = Some(Demo {
                    view: env("ANYBROWSER_DEMO_VIEW"),
                    search: env("ANYBROWSER_DEMO_SEARCH"),
                    bucket: env("ANYBROWSER_DEMO_BUCKET"),
                    prefix: env("ANYBROWSER_DEMO_PREFIX").unwrap_or_default(),
                    select: env("ANYBROWSER_DEMO_SELECT"),
                    show,
                    screenshot: env("ANYBROWSER_SCREENSHOT").map(PathBuf::from),
                    step: 0,
                    at: Instant::now(),
                });
                match env("ANYBROWSER_THEME").as_deref() {
                    Some("dark") => app.ctx.set_theme(egui::Theme::Dark),
                    Some("light") => app.ctx.set_theme(egui::Theme::Light),
                    _ => {}
                }
                app.connect(0);
                return app;
            }
        }
        if let Some(e) = load_error {
            app.toast_error(e);
        }
        let list = app.accounts.clone();
        let resumed = app
            .transfers
            .restore(|id| list.iter().find(|a| a.id == id).map(|a| Session::new(a.clone())));
        if resumed > 0 {
            app.toast_info(if resumed == 1 {
                "1 transferência da última sessão foi retomada".to_string()
            } else {
                format!("{resumed} transferências da última sessão foram retomadas")
            });
        }
        let index = state
            .last_account
            .and_then(|id| app.accounts.iter().position(|a| a.id == id))
            .or(if app.accounts.is_empty() { None } else { Some(0) });
        if let Some(i) = index.filter(|_| !state.disconnected) {
            app.connect(i);
        }
        app
    }

    fn save_ui_state(&self) {
        if self.demo.is_some() {
            return;
        }
        let state = UiState {
            last_account: self.last_account.clone(),
            disconnected: self.disconnected,
            hide_sidebar: !self.show_sidebar,
            show_inspector: self.show_inspector,
            hide_thumbnails: !self.show_thumbnails,
            view: self.view_mode as u8,
        };
        if let Ok(text) = serde_json::to_string(&state) {
            let _ = std::fs::create_dir_all(accounts::config_dir());
            let _ = std::fs::write(ui_state_path(), text);
        }
    }

    // -- notifications --------------------------------------------------------

    fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        let secs = match kind {
            ToastKind::Error => 7,
            _ => 3,
        };
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            until: Instant::now() + Duration::from_secs(secs),
            undo: false,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    fn toast_info(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Info);
    }

    fn toast_ok(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Success);
    }

    fn toast_error(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Error);
    }

    /// A notification with a "Desfazer" button, shown a little longer.
    fn toast_undo(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Success);
        if let Some(t) = self.toasts.last_mut() {
            t.undo = true;
            t.until = Instant::now() + Duration::from_secs(6);
        }
    }

    // -- background plumbing ------------------------------------------------

    fn spawn(&self, fut: impl Future<Output = Msg> + Send + 'static) -> tokio::task::AbortHandle {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let msg = fut.await;
            let _ = tx.send(msg);
            ctx.request_repaint();
        })
        .abort_handle()
    }

    fn job(
        &mut self,
        refresh: bool,
        refresh_buckets: bool,
        fut: impl Future<Output = Result<String>> + Send + 'static,
    ) {
        self.busy += 1;
        self.spawn(async move {
            Msg::Job {
                result: fut.await,
                refresh,
                refresh_buckets,
                undo: None,
            }
        });
    }

    /// A job that ⌘Z can undo once it succeeds.
    fn job_undo(&mut self, refresh: bool, undo: UndoOp, fut: impl Future<Output = Result<String>> + Send + 'static) {
        self.busy += 1;
        self.spawn(async move {
            Msg::Job {
                result: fut.await,
                refresh,
                refresh_buckets: false,
                undo: Some(undo),
            }
        });
    }

    fn handle_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Buckets(generation, result) => {
                    if generation != self.buckets_generation {
                        continue;
                    }
                    self.buckets_loading = false;
                    match result {
                        Ok(b) => {
                            self.connection_error = None;
                            self.buckets = b;
                            if let Some(cur) = &self.bucket {
                                if !self.buckets.iter().any(|b| &b.name == cur) {
                                    self.bucket = None;
                                    self.entries.clear();
                                    self.view.clear();
                                    self.view_dirty = true;
                                }
                            }
                        }
                        Err(e) => {
                            self.connection_error = Some(format!("{e:#}"));
                            self.toast_error(format!("Não foi possível listar os buckets. {e:#}"));
                        }
                    }
                }
                Msg::ListPage { generation, mut entries, next } => {
                    if generation == self.list_generation {
                        self.next_page = next;
                        if !self.replace_on_page {
                            // An item just created may already be in the list.
                            let known: HashSet<&str> = self.entries.iter().map(|e| e.key.as_str()).collect();
                            entries.retain(|e| !known.contains(e.key.as_str()));
                        } else if !entries.is_empty() || self.searched.is_empty() {
                            self.entries.clear();
                            self.replace_on_page = false;
                        }
                        let in_trash = self.in_trash() && self.searched.is_empty();
                        self.entries.extend(entries.into_iter().filter_map(|e| {
                            if in_trash {
                                if e.is_dir { trash::entry_for(&e) } else { None }
                            } else if e.key == trash::PREFIX {
                                None // the trash stays out of sight
                            } else {
                                Some(e)
                            }
                        }));
                        self.view_dirty = true;
                    }
                }
                Msg::ListDone { generation, result } => {
                    if generation == self.list_generation {
                        self.listing = false;
                        self.view_dirty = true;
                        if std::mem::take(&mut self.replace_on_page) && (result.is_ok() || !self.searched.is_empty()) {
                            self.entries.clear();
                        }
                        self.more_failed = result.is_err();
                        match result {
                            Ok(()) => {}
                            Err(e) if !self.searched.is_empty() => self.toast_error(format!("A busca falhou. {e:#}")),
                            Err(e) => self.toast_error(format!("Não foi possível abrir a pasta. {e:#}")),
                        }
                    }
                }
                Msg::Job { result, refresh, refresh_buckets, undo } => {
                    self.busy = self.busy.saturating_sub(1);
                    match result {
                        Ok(m) => match undo {
                            Some(op) => {
                                self.undo.push(op);
                                if self.undo.len() > 50 {
                                    self.undo.remove(0);
                                }
                                if !m.is_empty() {
                                    self.toast_undo(m);
                                }
                            }
                            None if m.is_empty() => {}
                            None => self.toast_ok(m),
                        },
                        Err(e) => self.toast_error(format!("{e:#}")),
                    }
                    if refresh {
                        self.auto_refresh();
                    }
                    if refresh_buckets {
                        self.load_buckets();
                    }
                }
                Msg::TransferFinished { bucket, key, open, failed, uploaded } => {
                    if let Some(path) = open {
                        if let Err(e) = open::that_detached(&path) {
                            self.toast_error(format!("Não foi possível abrir o arquivo: {e}"));
                        }
                    }
                    if let Some(e) = failed {
                        let name = key.rsplit('/').next().unwrap_or(&key).to_string();
                        self.toast_error(format!("Falha ao transferir \"{name}\": {e}"));
                    }
                    let parent = match key.rfind('/') {
                        Some(i) => &key[..=i],
                        None => "",
                    };
                    // Only an upload changes what is in the bucket.
                    if uploaded
                        && self.bucket.as_deref() == Some(bucket.as_str())
                        && parent.starts_with(self.prefix.as_str())
                    {
                        // Every refresh is billed: go slow while a batch is running.
                        let more = self.transfers.snapshot().iter().any(|t| t.direction == Direction::Upload && t.status().active());
                        let at = Instant::now() + Duration::from_millis(if more { 5000 } else { 600 });
                        self.refresh_pending = Some(self.refresh_pending.map_or(at, |p| p.min(at)));
                    }
                }
                Msg::TestConnection(result) => {
                    if let Some(d) = &mut self.accounts_sheet {
                        d.testing = false;
                        d.test_result = Some(match result {
                            Ok(0) => Ok("Conectado. Nenhum bucket ainda.".into()),
                            Ok(1) => Ok("Conectado. 1 bucket encontrado.".into()),
                            Ok(n) => Ok(format!("Conectado. {n} buckets encontrados.")),
                            Err(e) => Err(format!("{e:#}")),
                        });
                    }
                }
                Msg::Props { key, result } => {
                    let i = &mut self.inspector;
                    if i.key.as_deref() == Some(key.as_str()) {
                        match result {
                            Ok(props) => {
                                i.edit = props.clone();
                                i.props = Some(props);
                            }
                            Err(e) => i.error = Some(format!("{e:#}")),
                        }
                    }
                }
                Msg::Acl { key, result } => {
                    let i = &mut self.inspector;
                    if i.key.as_deref() == Some(key.as_str()) {
                        i.acl_loading = false;
                        i.acl = Some(match result {
                            Ok(acl) => acl,
                            Err(e) => (format!("Indisponível: {e:#}"), Vec::new()),
                        });
                    }
                }
                Msg::Versions { key, result } => {
                    let i = &mut self.inspector;
                    if i.key.as_deref() == Some(key.as_str()) {
                        i.versions_loading = false;
                        match result {
                            Ok(v) => i.versions = Some(v),
                            Err(e) => {
                                i.versions = Some(Vec::new());
                                i.error = Some(format!("Versões: {e:#}"));
                            }
                        }
                    }
                }
                Msg::Versioning { bucket, result } => {
                    if self.bucket.as_deref() == Some(bucket.as_str()) {
                        self.versioning = result.ok();
                    }
                }
                Msg::Presigned { key, result } => {
                    if let Some(s) = self.share.as_mut().filter(|s| s.key == key) {
                        s.loading = false;
                        match result {
                            Ok(url) => s.url = Some(url),
                            Err(e) => s.error = Some(format!("{e:#}")),
                        }
                    }
                }
                Msg::SyncPlan(result) => {
                    if let Some(s) = &mut self.sync {
                        s.planning = false;
                        match result {
                            Ok(plan) => s.plan = Some(plan),
                            Err(e) => s.error = Some(format!("{e:#}")),
                        }
                    }
                }
                Msg::Preview { key, result } => {
                    self.preview_counter += 1;
                    let counter = self.preview_counter;
                    let ctx = self.ctx.clone();
                    let name = [&self.quicklook, &self.gallery]
                        .into_iter()
                        .flatten()
                        .find(|q| q.key == key)
                        .map(|q| q.name.clone());
                    if let Some(name) = name {
                        let content = match result {
                            Err(e) => PreviewContent::None(format!("Não foi possível carregar: {e:#}")),
                            Ok((bytes, total)) => preview_from_bytes(&ctx, &name, bytes, total, counter),
                        };
                        for q in [&mut self.quicklook, &mut self.gallery].into_iter().flatten() {
                            if q.key == key {
                                q.content = content.clone();
                            }
                        }
                    }
                }
                Msg::Thumb { id, result } => {
                    let thumb = match result {
                        Ok(img) => Thumb::Ready(self.ctx.load_texture(&id, img, egui::TextureOptions::LINEAR)),
                        Err(_) => Thumb::Failed,
                    };
                    self.thumbs.insert(id, thumb);
                }
            }
        }
        if self.search_due.is_some_and(|at| Instant::now() >= at) {
            self.search_due = None;
            self.start_listing(true);
        } else if let Some(at) = self.search_due {
            self.ctx.request_repaint_after(at - Instant::now());
        }
        if let Some(at) = self.refresh_pending {
            if self.listing {
                // Let the running listing finish; its end wakes us up.
            } else if Instant::now() >= at {
                self.refresh_pending = None;
                self.auto_refresh();
            } else {
                self.ctx.request_repaint_after(at - Instant::now());
            }
        }
    }

    // -- navigation ---------------------------------------------------------

    fn connect(&mut self, index: usize) {
        let Some(session) = self.new_session(index) else {
            return;
        };
        self.reset_browser();
        self.last_account = Some(session.account.id.clone());
        self.account = Some(index);
        self.session = Some(session);
        self.disconnected = false;
        self.save_ui_state();
        self.load_buckets();
    }

    fn new_session(&mut self, index: usize) -> Option<Arc<Session>> {
        let account = self.accounts.get_mut(index)?;
        if account.secret.is_empty() {
            // The keyring may have been locked when the app started.
            account.load_secret();
        }
        Some(Session::new(account.clone()))
    }

    /// Clears everything that belongs to the open account and leaves none open.
    fn reset_browser(&mut self) {
        // Results still on their way belong to the account that left.
        self.buckets_generation += 1;
        self.stop_listing();
        self.next_page = None;
        self.stale = false;
        self.reveal_key = None;
        self.buckets_loading = false;
        self.replace_on_page = false;
        self.refresh_pending = None;
        self.search_due = None;
        self.searched.clear();
        self.filter.clear();
        self.account = None;
        self.session = None;
        self.connection_error = None;
        self.tabs = vec![None];
        self.active_tab = 0;
        self.bucket = None;
        self.versioning = None;
        self.prefix.clear();
        self.entries.clear();
        self.view.clear();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.back.clear();
        self.forward.clear();
        self.buckets.clear();
        self.bucket_filter.clear();
        self.thumbs.clear();
        self.gallery = None;
        self.rename = None;
        // Buckets of another account can have the same names.
        self.clip = None;
        self.undo.clear();
        self.view_dirty = true;
        self.inspector.reset_for(None);
    }

    /// Closes the account but keeps it saved, pausing its transfers.
    fn disconnect(&mut self) {
        let Some(id) = self.account.and_then(|i| self.accounts.get(i)).map(|a| a.id.clone()) else {
            return;
        };
        let paused = self.transfers.pause_account(&id);
        self.reset_browser();
        self.disconnected = true;
        self.save_ui_state();
        self.toast_info(match paused {
            0 => "Conta desconectada".to_string(),
            1 => "Conta desconectada. 1 transferência foi pausada.".to_string(),
            n => format!("Conta desconectada. {n} transferências foram pausadas."),
        });
    }

    /// Connects again to the open account, staying in the same folder, or to
    /// the last one used.
    fn reconnect(&mut self) {
        let Some(index) = self.account else {
            if let Some(i) = self.last_account_index() {
                self.connect(i);
            }
            return;
        };
        self.session = self.new_session(index);
        self.connection_error = None;
        self.thumbs.retain(|_, t| matches!(t, Thumb::Ready(_)));
        self.load_buckets();
        self.start_listing(true);
    }

    fn last_account_index(&self) -> Option<usize> {
        let id = self.last_account.as_ref()?;
        self.accounts.iter().position(|a| &a.id == id)
    }

    fn save_accounts(&mut self) -> Result<()> {
        if self.demo.is_some() {
            return Ok(());
        }
        let plain = |list: &[Account]| list.iter().filter(|a| a.secret_in_plain_text()).count();
        let before = plain(&self.accounts);
        accounts::save(&mut self.accounts)?;
        if plain(&self.accounts) > before {
            self.toast_error("Cofre de senhas indisponível: a secret key foi salva no arquivo de configuração.");
        }
        Ok(())
    }

    fn ask_remove_account(&mut self, index: usize) {
        let Some(a) = self.accounts.get(index) else { return };
        self.confirm = Some(Confirm {
            title: format!("Remover a conta \"{}\"?", a.name),
            text: "A conta e a secret key salva saem do Any Browser, e as transferências dela são canceladas. Os buckets e arquivos no S3 não são alterados.".into(),
            button: "Remover".into(),
            action: ConfirmAction::RemoveAccount(a.id.clone()),
        });
    }

    fn remove_account(&mut self, id: &str) {
        let old = self.accounts.clone();
        self.accounts.retain(|a| a.id != id);
        if let Err(e) = self.save_accounts() {
            self.accounts = old;
            self.toast_error(format!("Não foi possível remover a conta: {e:#}"));
            return;
        }
        self.accounts_changed(old, None);
        self.toast_ok("Conta removida do Any Browser");
    }

    /// Follows up on a new account list: forgets removed accounts and connects
    /// only when needed, so editing one account does not leave another.
    fn accounts_changed(&mut self, old: Vec<Account>, selected: Option<usize>) {
        for gone in old.iter().filter(|o| !self.accounts.iter().any(|a| a.id == o.id)) {
            self.transfers.remove_account(&gone.id);
            if self.demo.is_none() {
                accounts::forget_secret(&gone.id);
            }
        }
        for a in &self.accounts {
            self.transfers.set_read_only(&a.id, a.read_only);
        }
        let current = self.account.and_then(|i| old.get(i)).map(|a| a.id.clone());
        let target = connect_after_edit(&old, &self.accounts, current.as_deref(), selected);
        self.account = current.and_then(|id| self.accounts.iter().position(|a| a.id == id));
        if let Some(i) = target {
            self.connect(i);
        } else if let Some(i) = self.account {
            let on = self.accounts[i].read_only;
            self.apply_read_only(on);
        } else {
            self.reset_browser();
            self.disconnected = !self.accounts.is_empty();
        }
        if self.last_account_index().is_none() {
            self.last_account = None;
        }
        self.save_ui_state();
    }

    // -- read-only mode -----------------------------------------------------

    fn read_only(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.read_only())
    }

    /// Call before changing anything on the server. In read-only mode it says
    /// so and returns true.
    fn deny_write(&mut self) -> bool {
        let deny = self.read_only();
        if deny {
            self.toast_info("Esta conta está em modo somente leitura.");
        }
        deny
    }

    fn apply_read_only(&mut self, on: bool) {
        if let Some(s) = &self.session {
            s.set_read_only(on);
        }
        if on {
            self.rename = None;
            self.clip = None;
        }
    }

    fn toggle_read_only(&mut self) {
        let Some(i) = self.account else { return };
        let on = !self.accounts[i].read_only;
        self.accounts[i].read_only = on;
        if let Err(e) = self.save_accounts() {
            self.accounts[i].read_only = !on;
            self.toast_error(format!("Não foi possível salvar: {e:#}"));
            return;
        }
        let id = self.accounts[i].id.clone();
        self.transfers.set_read_only(&id, on);
        self.apply_read_only(on);
        self.toast_info(if on {
            "Somente leitura: dá para ver e baixar, sem alterar nada"
        } else {
            "Edição liberada nesta conta"
        });
    }

    fn load_buckets(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        self.buckets_loading = true;
        self.buckets_generation += 1;
        let generation = self.buckets_generation;
        self.spawn(async move { Msg::Buckets(generation, session.list_buckets().await) });
    }

    fn location(&self) -> Option<(String, String)> {
        self.bucket.clone().map(|b| (b, self.prefix.clone()))
    }

    fn go_to(&mut self, bucket: String, prefix: String, record: bool) {
        if record {
            if let Some(loc) = self.location() {
                if loc != (bucket.clone(), prefix.clone()) {
                    self.back.push(loc);
                    self.forward.clear();
                }
            }
        }
        if self.bucket.as_deref() != Some(bucket.as_str()) {
            self.bucket = Some(bucket.clone());
            self.versioning = None;
            if let Some(session) = self.session.clone() {
                let b = bucket.clone();
                self.spawn(async move {
                    Msg::Versioning {
                        result: session.versioning(&b).await,
                        bucket: b,
                    }
                });
            }
        }
        self.prefix = prefix;
        self.filter.clear();
        self.search_due = None;
        self.rename = None;
        self.refresh();
    }

    fn open_bucket(&mut self, name: String) {
        self.go_to(name, String::new(), true);
    }

    fn navigate(&mut self, prefix: String) {
        if let Some(b) = self.bucket.clone() {
            self.go_to(b, prefix, true);
        }
    }

    fn parent_prefix(&self) -> Option<String> {
        if self.prefix.is_empty() {
            return None;
        }
        let trimmed = self.prefix.trim_end_matches('/');
        Some(match trimmed.rfind('/') {
            Some(i) => trimmed[..=i].to_string(),
            None => String::new(),
        })
    }

    fn go_up(&mut self) {
        if let Some(p) = self.parent_prefix() {
            let child = self.prefix.clone();
            self.reveal_key = Some(child.clone());
            self.navigate(p);
            // Like Finder: the folder you came from stays selected.
            self.selected.insert(child);
        }
    }

    fn go_back(&mut self) {
        if let Some((b, p)) = self.back.pop() {
            if let Some(cur) = self.location() {
                self.forward.push(cur);
            }
            self.go_to(b, p, false);
        }
    }

    fn go_forward(&mut self) {
        if let Some((b, p)) = self.forward.pop() {
            if let Some(cur) = self.location() {
                self.back.push(cur);
            }
            self.go_to(b, p, false);
        }
    }

    fn refresh(&mut self) {
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.start_listing(false);
    }

    fn refresh_keep_selection(&mut self) {
        self.start_listing(true);
    }

    /// Refreshes after a change. A long list would take many requests each
    /// time, so there the user is offered to refresh instead.
    fn auto_refresh(&mut self) {
        if self.entries.len() > AUTO_REFRESH_MAX {
            self.stale = true;
        } else {
            self.start_listing(true);
        }
    }

    /// Stops the listing in progress and drops what is still on its way.
    fn stop_listing(&mut self) {
        self.list_generation += 1;
        self.listing = false;
        if let Some(t) = self.list_task.take() {
            t.abort();
        }
    }

    fn in_trash(&self) -> bool {
        self.prefix == trash::PREFIX
    }

    /// The search box looks beyond the open folder.
    fn deep_search(&self) -> bool {
        !self.filter.is_empty() && self.search_scope != SearchScope::Folder && !self.in_trash()
    }

    /// Lists the open folder, or runs the search when one is active: the
    /// first page, or as much as was loaded. With `keep`, the current list
    /// stays until the new one arrives.
    fn start_listing(&mut self, keep: bool) {
        if self.session.is_none() || self.bucket.is_none() {
            return;
        }
        self.stop_listing();
        let selected = self.selected.iter().next().filter(|_| keep && self.selected.len() == 1).cloned();
        let mut pages = Pages { until: self.reveal_key.take().or(selected), ..Pages::first(1) };
        if self.deep_search() {
            self.searched = self.filter.clone();
            pages = Pages::first(SEARCH_PAGES);
        } else {
            if keep && self.searched.is_empty() {
                pages.max = self.entries.len().div_ceil(PAGE_SIZE).max(1);
            }
            self.searched.clear();
        }
        self.replace_on_page = keep;
        if !keep {
            self.entries.clear();
            self.view.clear();
            self.next_page = None;
        }
        self.stale = false;
        self.search_due = None;
        self.fetch(pages);
    }

    /// Continues a listing or search from where it stopped.
    fn load_more(&mut self, max: usize) {
        if self.listing || self.next_page.is_none() {
            return;
        }
        self.fetch(Pages { from: self.next_page.clone(), max, until: None });
    }

    /// Loads the next page as the end of the list comes near. Only in name
    /// order, the server's own: in any other, new items would land anywhere.
    fn scrolled_to(&mut self, last_visible: usize) {
        if last_visible + LOAD_AHEAD >= self.view.len() && self.loads_by_scrolling() {
            self.load_more(1);
        }
    }

    fn loads_by_scrolling(&self) -> bool {
        self.sort == (SortColumn::Name, true) && self.filter.is_empty() && !self.more_failed
    }

    fn fetch(&mut self, pages: Pages) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let generation = self.list_generation;
        self.view_dirty = true;
        self.listing = true;
        self.more_failed = false;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let send = move |entries: Vec<Entry>, next: Option<String>| {
            let _ = tx.send(Msg::ListPage { generation, entries, next });
            ctx.request_repaint();
        };
        let task = if !self.searched.is_empty() {
            let base = match self.search_scope {
                SearchScope::Bucket => String::new(),
                _ => self.prefix.clone(),
            };
            let query = self.searched.clone();
            let seen = match pages.from {
                Some(_) => self.entries.iter().filter(|e| e.is_dir).map(|e| e.key.clone()).collect(),
                None => HashSet::new(),
            };
            self.spawn(async move {
                let result = session.search(&bucket, &base, &query, SEARCH_LIMIT, pages, seen, send).await;
                Msg::ListDone { generation, result }
            })
        } else {
            let prefix = self.prefix.clone();
            // A refresh swaps the list in one go, so it does not shrink and
            // jump. Otherwise send ever bigger batches: each one is sorted.
            let hold = self.replace_on_page;
            let mut sent = if hold { 0 } else { self.entries.len() };
            self.spawn(async move {
                let mut batch = Vec::new();
                let mut next = pages.from.clone();
                let result = session
                    .list_folder(&bucket, &prefix, pages, |entries, token| {
                        batch.extend(entries);
                        next = token;
                        if !hold && batch.len() >= sent.clamp(1, 50 * PAGE_SIZE) {
                            sent += batch.len();
                            send(std::mem::take(&mut batch), next.clone());
                        }
                    })
                    .await;
                if !hold || result.is_ok() {
                    send(batch, next);
                }
                Msg::ListDone { generation, result }
            })
        };
        self.list_task = Some(task);
    }

    /// Called when the search text changes.
    fn on_filter_changed(&mut self) {
        self.view_dirty = true;
        if self.filter.is_empty() {
            self.search_due = None;
            if !self.searched.is_empty() {
                // Back from search results to the folder.
                self.start_listing(false);
            }
        } else if self.deep_search() {
            self.search_due = Some(Instant::now() + Duration::from_millis(350));
        }
    }

    fn set_search_scope(&mut self, scope: SearchScope) {
        if self.search_scope == scope {
            return;
        }
        self.search_scope = scope;
        if self.filter.is_empty() {
            return;
        }
        if scope == SearchScope::Folder {
            if !self.searched.is_empty() {
                self.start_listing(false);
            }
        } else {
            self.start_listing(true);
        }
    }

    /// Search result → its folder, with the item selected.
    fn reveal(&mut self, e: &Entry) {
        let Some(bucket) = self.bucket.clone() else { return };
        self.reveal_key = Some(e.key.clone());
        self.go_to(bucket, parent_of(&e.key), true);
        self.selected.insert(e.key.clone());
    }

    fn rebuild_view(&mut self) {
        if !self.view_dirty {
            return;
        }
        self.view_dirty = false;
        let cursor_key = self.cursor.and_then(|c| self.view.get(c)).map(|&i| self.entries.get(i).map(|e| e.key.clone())).flatten();
        let filter = self.filter.to_lowercase();
        let mut view: Vec<usize> = (0..self.entries.len())
            .filter(|&i| filter.is_empty() || self.entries[i].name.to_lowercase().contains(&filter))
            .collect();
        let (col, asc) = self.sort;
        let entries = &self.entries;
        view.sort_by(|&a, &b| {
            let (a, b) = (&entries[a], &entries[b]);
            let ord = match col {
                SortColumn::Name => b.is_dir.cmp(&a.is_dir).then_with(|| natord(&a.name, &b.name)),
                SortColumn::Size => a.size.cmp(&b.size).then_with(|| natord(&a.name, &b.name)),
                SortColumn::Modified => a.modified.cmp(&b.modified).then_with(|| natord(&a.name, &b.name)),
                SortColumn::Kind => theme::kind_label(&a.name, a.is_dir)
                    .cmp(&theme::kind_label(&b.name, b.is_dir))
                    .then_with(|| natord(&a.name, &b.name)),
            };
            if asc { ord } else { ord.reverse() }
        });
        self.view = view;
        // Drop selected keys that are gone; keep the cursor on the same item.
        let present: HashSet<&String> = self.view.iter().map(|&i| &self.entries[i].key).collect();
        if !self.listing {
            self.selected.retain(|k| present.contains(k));
        }
        self.cursor = cursor_key.and_then(|k| self.view.iter().position(|&i| self.entries[i].key == k));
        if self.cursor.is_none() && self.selected.len() == 1 {
            let k = self.selected.iter().next().cloned().unwrap_or_default();
            self.cursor = self.view.iter().position(|&i| self.entries[i].key == k);
            self.scroll_to = self.cursor;
        }
    }

    fn selected_entries(&self) -> Vec<Entry> {
        self.view
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .filter(|e| self.selected.contains(&e.key))
            .cloned()
            .collect()
    }

    fn select_only(&mut self, vi: usize) {
        if let Some(&i) = self.view.get(vi) {
            self.selected.clear();
            self.selected.insert(self.entries[i].key.clone());
            self.cursor = Some(vi);
            self.anchor = Some(vi);
            self.scroll_to = Some(vi);
        }
    }

    // -- actions ------------------------------------------------------------

    fn open_accounts_sheet(&mut self) {
        let mut list = self.accounts.clone();
        if list.is_empty() {
            list.push(Account::new_blank());
        }
        self.accounts_sheet = Some(AccountsSheet {
            selected: self.account.unwrap_or(0).min(list.len() - 1),
            list,
            show_secret: false,
            testing: false,
            test_result: None,
        });
    }

    fn upload_paths(&mut self, paths: Vec<PathBuf>) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            self.toast_error("Abra um bucket antes de enviar arquivos.");
            return;
        };
        let prefix = self.prefix.clone();
        let manager = self.transfers.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn_blocking(move || {
            let mut n = 0;
            for path in paths {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if path.is_dir() {
                    for (file, rel, size, _) in transfer::walk_local(&path) {
                        manager.enqueue(
                            session.clone(),
                            Direction::Upload,
                            bucket.clone(),
                            format!("{prefix}{name}/{rel}"),
                            file,
                            size,
                            None,
                            false,
                        );
                        n += 1;
                    }
                } else if path.is_file() {
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    manager.enqueue(
                        session.clone(),
                        Direction::Upload,
                        bucket.clone(),
                        format!("{prefix}{name}"),
                        path,
                        size,
                        None,
                        false,
                    );
                    n += 1;
                }
            }
            let _ = tx.send(Msg::Job {
                result: Ok(match n {
                    0 => String::new(),
                    1 => "Enviando 1 arquivo".into(),
                    n => format!("Enviando {n} arquivos"),
                }),
                refresh: false,
                refresh_buckets: false,
                undo: None,
            });
            ctx.request_repaint();
        });
        self.busy += 1;
    }

    fn pick_and_upload_files(&mut self) {
        if self.deny_write() {
            return;
        }
        if let Some(files) = rfd::FileDialog::new().set_title("Enviar arquivos").pick_files() {
            self.upload_paths(files);
        }
    }

    fn pick_and_upload_folder(&mut self) {
        if self.deny_write() {
            return;
        }
        if let Some(dir) = rfd::FileDialog::new().set_title("Enviar pasta").pick_folder() {
            self.upload_paths(vec![dir]);
        }
    }

    /// Double-click / ⌘O on a file: download to a temp folder and open it.
    fn open_file(&mut self, entry: &Entry) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let dir = std::env::temp_dir()
            .join("any-browser")
            .join(format!("{:x}", chrono::Utc::now().timestamp_millis()));
        let Some(path) = transfer::safe_local_path(&dir, &entry.name) else {
            return;
        };
        self.transfers.enqueue(
            session,
            Direction::Download,
            bucket,
            entry.key.clone(),
            path,
            entry.size,
            None,
            true,
        );
        self.toast_info(format!("Abrindo \"{}\"…", entry.name));
    }

    fn open_entry(&mut self, entry: Entry) {
        if trash::is_trash_key(&entry.key) {
            self.toast_info("Para abrir este item, ponha-o de volta primeiro.");
            return;
        }
        if entry.is_dir {
            self.navigate(entry.key);
        } else {
            self.open_file(&entry);
        }
    }

    fn download_selected(&mut self) {
        let items = self.selected_entries();
        if items.is_empty() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        if items.len() == 1 && !items[0].is_dir {
            let item = &items[0];
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Salvar como")
                .set_file_name(&item.name)
                .save_file()
            {
                self.transfers.enqueue(
                    session,
                    Direction::Download,
                    bucket,
                    item.key.clone(),
                    path,
                    item.size,
                    None,
                    false,
                );
                self.toast_info(format!("Baixando \"{}\"", item.name));
            }
            return;
        }
        let Some(dir) = rfd::FileDialog::new().set_title("Baixar para…").pick_folder() else {
            return;
        };
        let manager = self.transfers.clone();
        self.job(false, false, async move {
            let mut n = 0;
            for item in items {
                if item.is_dir {
                    let root = dir.join(&item.name);
                    for o in session.list_all(&bucket, &item.key).await? {
                        if o.key.ends_with('/') {
                            continue;
                        }
                        let rel = &o.key[item.key.len()..];
                        if let Some(local) = transfer::safe_local_path(&root, rel) {
                            manager.enqueue(
                                session.clone(),
                                Direction::Download,
                                bucket.clone(),
                                o.key.clone(),
                                local,
                                o.size,
                                None,
                                false,
                            );
                            n += 1;
                        }
                    }
                } else if let Some(local) = transfer::safe_local_path(&dir, &item.name) {
                    manager.enqueue(
                        session.clone(),
                        Direction::Download,
                        bucket.clone(),
                        item.key.clone(),
                        local,
                        item.size,
                        None,
                        false,
                    );
                    n += 1;
                }
            }
            Ok(match n {
                1 => "Baixando 1 arquivo".into(),
                n => format!("Baixando {n} arquivos"),
            })
        });
    }

    /// ⌘⌫: move the selection to the trash, no questions asked (it can be undone).
    fn trash_selected(&mut self) {
        if self.deny_write() {
            return;
        }
        if self.in_trash() {
            self.ask_delete_selected();
            return;
        }
        let keys = self.selected_entries().into_iter().map(|e| e.key).collect();
        self.trash_keys(keys);
    }

    /// Moves items of the open bucket to its trash.
    fn trash_keys(&mut self, keys: Vec<String>) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        if keys.is_empty() || keys.iter().any(|k| trash::is_trash_key(k)) {
            return;
        }
        let millis = chrono::Utc::now().timestamp_millis();
        let mut pairs = Vec::new();
        for k in &keys {
            self.trash_seq += 1;
            pairs.push((k.clone(), trash::trash_key(k, millis, self.trash_seq)));
        }
        let gone: HashSet<&String> = pairs.iter().map(|p| &p.0).collect();
        self.entries.retain(|e| !gone.contains(&e.key));
        self.selected.clear();
        self.view_dirty = true;
        self.rebuild_view();
        let n = pairs.len();
        let undo = UndoOp::Trash { bucket: bucket.clone(), items: pairs.clone() };
        self.job_undo(true, undo, async move {
            for (original, in_trash) in &pairs {
                session.copy_tree(&bucket, original, &bucket, in_trash, true).await?;
            }
            Ok(if n == 1 { "1 item movido para a Lixeira".into() } else { format!("{n} itens movidos para a Lixeira") })
        });
    }

    /// In the trash: put the selected items back where they were.
    fn put_back_selected(&mut self) {
        if self.deny_write() {
            return;
        }
        let items = self.selected_entries();
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let pairs: Vec<(String, String)> = items
            .iter()
            .filter_map(|e| trash::parse(&e.key).map(|(orig, _)| (e.key.clone(), orig)))
            .collect();
        if pairs.is_empty() {
            return;
        }
        let gone: HashSet<&String> = pairs.iter().map(|p| &p.0).collect();
        self.entries.retain(|e| !gone.contains(&e.key));
        self.selected.clear();
        self.view_dirty = true;
        self.rebuild_view();
        let n = pairs.len();
        self.job(true, false, async move {
            for (in_trash, original) in &pairs {
                // Never overwrite something that took its place.
                let taken = if original.ends_with('/') {
                    !session.list_all(&bucket, original).await?.is_empty()
                } else {
                    session.head(&bucket, original).await.is_ok()
                };
                let dst = if taken { copy_name(original) } else { original.clone() };
                session.copy_tree(&bucket, in_trash, &bucket, &dst, true).await?;
            }
            Ok(if n == 1 { "1 item posto de volta".into() } else { format!("{n} itens postos de volta") })
        });
    }

    fn ask_empty_trash(&mut self) {
        if self.deny_write() {
            return;
        }
        let Some(bucket) = self.bucket.clone() else { return };
        self.confirm = Some(Confirm {
            title: "Esvaziar a Lixeira?".into(),
            text: format!("Os itens na Lixeira de \"{bucket}\" serão apagados para sempre. Esta ação não pode ser desfeita."),
            button: "Esvaziar".into(),
            action: ConfirmAction::EmptyTrash(bucket),
        });
    }

    fn undo_last(&mut self) {
        if self.deny_write() {
            return;
        }
        let Some(op) = self.undo.pop() else {
            self.toast_info("Nada para desfazer");
            return;
        };
        let Some(session) = self.session.clone() else { return };
        let millis = chrono::Utc::now().timestamp_millis();
        let seq = self.trash_seq;
        if let UndoOp::Copy { keys, .. } = &op {
            self.trash_seq += keys.len();
        }
        self.job(true, false, async move {
            match op {
                UndoOp::Trash { bucket, items } => {
                    for (original, in_trash) in &items {
                        session.copy_tree(&bucket, in_trash, &bucket, original, true).await?;
                    }
                    Ok(if items.len() == 1 { "1 item restaurado".into() } else { format!("{} itens restaurados", items.len()) })
                }
                UndoOp::Move { src_bucket, dst_bucket, items } => {
                    for (from, to) in &items {
                        session.copy_tree(&dst_bucket, to, &src_bucket, from, true).await?;
                    }
                    Ok("Desfeito".into())
                }
                UndoOp::Copy { bucket, keys } => {
                    for (i, k) in keys.iter().enumerate() {
                        session.copy_tree(&bucket, k, &bucket, &trash::trash_key(k, millis, seq + i + 1), true).await?;
                    }
                    Ok("Cópia desfeita; as cópias foram para a Lixeira".into())
                }
                UndoOp::NewFolder { bucket, key } => {
                    if session.list_all(&bucket, &key).await?.iter().any(|o| o.key != key) {
                        anyhow::bail!("A pasta não está mais vazia; mova-a para a Lixeira se quiser apagá-la.");
                    }
                    session.delete_keys(&bucket, &[key]).await?;
                    Ok("Pasta removida".into())
                }
            }
        });
    }

    /// Delete for good, after asking.
    fn ask_delete_selected(&mut self) {
        if self.deny_write() {
            return;
        }
        let items = self.selected_entries();
        let Some(bucket) = self.bucket.clone() else {
            return;
        };
        if items.is_empty() {
            return;
        }
        if self.in_trash() {
            let keys: Vec<String> = items.iter().filter_map(|e| trash::item_folder(&e.key)).collect();
            let title = if items.len() == 1 {
                format!("Apagar \"{}\" para sempre?", items[0].name)
            } else {
                format!("Apagar {} itens para sempre?", items.len())
            };
            self.confirm = Some(Confirm {
                title,
                text: "Esta ação não pode ser desfeita.".into(),
                button: "Apagar".into(),
                action: ConfirmAction::DeleteKeys { bucket, keys },
            });
            return;
        }
        let (title, text) = if items.len() == 1 {
            let it = &items[0];
            if it.is_dir {
                (
                    format!("Apagar a pasta \"{}\"?", it.name),
                    "A pasta e tudo o que há dentro dela serão apagados. Esta ação não pode ser desfeita.".to_string(),
                )
            } else {
                (
                    format!("Apagar \"{}\"?", it.name),
                    "Este item será apagado imediatamente. Esta ação não pode ser desfeita.".to_string(),
                )
            }
        } else {
            let folders = items.iter().any(|e| e.is_dir);
            (
                format!("Apagar {} itens?", items.len()),
                if folders {
                    "Os itens selecionados e todo o conteúdo das pastas serão apagados imediatamente. Esta ação não pode ser desfeita."
                } else {
                    "Os itens selecionados serão apagados imediatamente. Esta ação não pode ser desfeita."
                }
                .to_string(),
            )
        };
        self.confirm = Some(Confirm {
            title,
            text,
            button: "Apagar".into(),
            action: ConfirmAction::DeleteKeys {
                bucket,
                keys: items.into_iter().map(|e| e.key).collect(),
            },
        });
    }

    fn copy_selected(&mut self, cut: bool) {
        if self.deny_write() {
            return;
        }
        let Some(bucket) = self.bucket.clone() else {
            return;
        };
        let keys: Vec<String> = self.selected_entries().into_iter().map(|e| e.key).collect();
        if keys.is_empty() {
            return;
        }
        let n = keys.len();
        self.clip = Some(Clip { bucket, keys, cut });
        let what = if n == 1 { "1 item".to_string() } else { format!("{n} itens") };
        self.toast_info(if cut {
            format!("{what} pronto(s) para mover — abra o destino e cole")
        } else {
            format!("{what} copiado(s)")
        });
    }

    fn paste(&mut self) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let Some(clip) = self.clip.take() else {
            return;
        };
        let prefix = self.prefix.clone();
        let cut = clip.cut;
        if !cut {
            self.clip = Some(Clip {
                bucket: clip.bucket.clone(),
                keys: clip.keys.clone(),
                cut: false,
            });
        }
        let pairs: Vec<(String, String)> = clip
            .keys
            .iter()
            .map(|key| {
                let name = key.trim_end_matches('/').rsplit('/').next().unwrap_or(key);
                let mut dst = if key.ends_with('/') {
                    format!("{prefix}{name}/")
                } else {
                    format!("{prefix}{name}")
                };
                // Pasting next to the original makes "name copy", like Finder.
                if !cut && clip.bucket == bucket && &dst == key {
                    dst = copy_name(&dst);
                }
                (key.clone(), dst)
            })
            .filter(|(from, to)| !(clip.bucket == bucket && from == to))
            .collect();
        if pairs.is_empty() {
            return;
        }
        let undo = if cut {
            UndoOp::Move { src_bucket: clip.bucket.clone(), dst_bucket: bucket.clone(), items: pairs.clone() }
        } else {
            UndoOp::Copy { bucket: bucket.clone(), keys: pairs.iter().map(|p| p.1.clone()).collect() }
        };
        self.job_undo(true, undo, async move {
            let mut n = 0;
            for (from, to) in &pairs {
                n += session.copy_tree(&clip.bucket, from, &bucket, to, cut).await?;
            }
            Ok(match (n, cut) {
                (1, true) => "1 item movido".into(),
                (1, false) => "1 item copiado".into(),
                (n, true) => format!("{n} itens movidos"),
                (n, false) => format!("{n} itens copiados"),
            })
        });
    }

    fn start_rename(&mut self) {
        let items = self.selected_entries();
        if items.len() != 1 || self.read_only() {
            return;
        }
        let it = &items[0];
        self.rename = Some(Rename {
            key: it.key.clone(),
            is_dir: it.is_dir,
            text: it.name.clone(),
            focus: true,
        });
    }

    fn commit_rename(&mut self) {
        let Some(r) = self.rename.take() else { return };
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let name = r.text.trim().trim_matches('/').to_string();
        if name.is_empty() || name.contains('/') {
            if name.contains('/') {
                self.toast_error("O nome não pode conter \"/\".");
            }
            return;
        }
        // The item's own folder (search results can come from anywhere).
        let parent = parent_of(&r.key);
        let dst = if r.is_dir {
            format!("{parent}{name}/")
        } else {
            format!("{parent}{name}")
        };
        if dst == r.key {
            return;
        }
        if self.entries.iter().any(|e| e.key == dst) {
            self.toast_error(format!("Já existe um item chamado \"{name}\"."));
            return;
        }
        // Show the new name right away; the listing refresh confirms it.
        if let Some(e) = self.entries.iter_mut().find(|e| e.key == r.key) {
            e.name = name.clone();
            e.key = dst.clone();
            self.view_dirty = true;
        }
        self.selected.clear();
        self.selected.insert(dst.clone());
        let key = r.key;
        let partial = self.next_page.is_some() || !self.searched.is_empty();
        let undo = UndoOp::Move { src_bucket: bucket.clone(), dst_bucket: bucket.clone(), items: vec![(key.clone(), dst.clone())] };
        self.job_undo(true, undo, async move {
            // The name may be taken by an item that is not in the list.
            if partial && session.exists(&bucket, &dst).await? {
                anyhow::bail!("Já existe um item chamado \"{name}\".");
            }
            session.copy_tree(&bucket, &key, &bucket, &dst, true).await?;
            Ok(String::new())
        });
    }

    fn load_inspector(&mut self, key: String) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        self.inspector.reset_for(Some(key.clone()));
        self.spawn(async move {
            Msg::Props {
                result: session.head(&bucket, &key).await,
                key,
            }
        });
    }

    fn load_acl(&mut self) {
        let (Some(session), Some(bucket), Some(key)) =
            (self.session.clone(), self.bucket.clone(), self.inspector.key.clone())
        else {
            return;
        };
        self.inspector.acl_loading = true;
        self.spawn(async move {
            Msg::Acl {
                result: session.get_acl(&bucket, &key).await,
                key,
            }
        });
    }

    fn load_versions(&mut self) {
        let (Some(session), Some(bucket), Some(key)) =
            (self.session.clone(), self.bucket.clone(), self.inspector.key.clone())
        else {
            return;
        };
        self.inspector.versions_loading = true;
        self.spawn(async move {
            Msg::Versions {
                result: session.versions(&bucket, &key).await,
                key,
            }
        });
    }

    fn update_inspector_target(&mut self) {
        if !self.show_inspector {
            return;
        }
        let sel = self.selected_entries();
        let want = (sel.len() == 1 && !sel[0].is_dir).then(|| sel[0].key.clone());
        match want {
            None => {
                if self.inspector.key.is_some() {
                    self.inspector.reset_for(None);
                }
                self.inspector.pending = None;
            }
            Some(k) if self.inspector.key.as_deref() == Some(k.as_str()) => {
                self.inspector.pending = None;
            }
            Some(k) => {
                // Wait for the selection to settle (arrowing through a list).
                let due = match &self.inspector.pending {
                    Some((pk, at)) if *pk == k => *at,
                    _ => {
                        let at = Instant::now() + Duration::from_millis(160);
                        self.inspector.pending = Some((k.clone(), at));
                        at
                    }
                };
                if Instant::now() >= due {
                    self.inspector.pending = None;
                    self.load_inspector(k);
                } else {
                    self.ctx.request_repaint_after(due - Instant::now());
                }
            }
        }
        let i = &self.inspector;
        if i.key.is_some() && i.tab == InfoTab::Access && i.acl.is_none() && !i.acl_loading {
            self.load_acl();
        }
        let i = &self.inspector;
        if i.key.is_some() && i.tab == InfoTab::Versions && i.versions.is_none() && !i.versions_loading {
            self.load_versions();
        }
    }

    fn open_share(&mut self, entry: &Entry) {
        let Some(bucket) = self.bucket.clone() else {
            return;
        };
        self.share = Some(ShareSheet {
            bucket,
            key: entry.key.clone(),
            hours: 24,
            url: None,
            loading: false,
            error: None,
        });
        self.generate_link();
    }

    fn generate_link(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some(s) = &mut self.share else { return };
        s.loading = true;
        s.url = None;
        s.error = None;
        let (bucket, key, hours) = (s.bucket.clone(), s.key.clone(), s.hours);
        self.spawn(async move {
            Msg::Presigned {
                result: session.presign(&bucket, &key, Duration::from_secs(hours * 3600)).await,
                key,
            }
        });
    }

    fn open_quicklook(&mut self, entry: &Entry) {
        if entry.is_dir {
            return;
        }
        if let Some(q) = self.load_preview(entry) {
            if let Some(old) = self.quicklook.replace(q) {
                self.forget_preview(&old);
            }
        }
    }

    /// Frees the image bytes a preview held (unless the other preview shows it).
    fn forget_preview(&self, q: &QuickLook) {
        if let PreviewContent::Image(uri) = &q.content {
            let in_use = [&self.quicklook, &self.gallery]
                .into_iter()
                .flatten()
                .any(|o| matches!(&o.content, PreviewContent::Image(u) if u == uri));
            if !in_use {
                self.ctx.forget_image(uri);
            }
        }
    }

    /// Starts loading a preview of a file (image or text).
    fn load_preview(&mut self, entry: &Entry) -> Option<QuickLook> {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return None;
        };
        let kind = preview_kind(&entry.name);
        let mut q = QuickLook {
            key: entry.key.clone(),
            name: entry.name.clone(),
            size: entry.size,
            content: PreviewContent::Loading,
        };
        let max = match kind {
            PreviewKind::Image if entry.size <= PREVIEW_IMAGE_MAX => Some(entry.size.max(1)),
            PreviewKind::Image => {
                q.content = PreviewContent::None("Imagem grande demais para pré-visualizar.".into());
                None
            }
            PreviewKind::Text => Some(PREVIEW_TEXT_MAX),
            PreviewKind::Unknown if entry.size <= PREVIEW_TEXT_MAX => Some(PREVIEW_TEXT_MAX),
            PreviewKind::Unknown => {
                q.content = PreviewContent::None(String::new());
                None
            }
        };
        if let Some(max) = max {
            let key = entry.key.clone();
            self.spawn(async move {
                Msg::Preview {
                    result: session.get_bytes(&bucket, &key, max).await,
                    key,
                }
            });
        }
        Some(q)
    }

    // -- tabs ---------------------------------------------------------------

    fn take_tab(&mut self) -> TabState {
        TabState {
            bucket: self.bucket.take(),
            versioning: self.versioning.take(),
            prefix: std::mem::take(&mut self.prefix),
            entries: std::mem::take(&mut self.entries),
            next_page: self.next_page.take(),
            stale: std::mem::take(&mut self.stale),
            filter: std::mem::take(&mut self.filter),
            sort: self.sort,
            selected: std::mem::take(&mut self.selected),
            cursor: self.cursor.take(),
            back: std::mem::take(&mut self.back),
            forward: std::mem::take(&mut self.forward),
            view_mode: self.view_mode,
            search_scope: self.search_scope,
        }
    }

    /// Brings a tab to the front: shows what it had and refreshes it.
    fn put_tab(&mut self, t: TabState) {
        // Results still arriving for the tab that left are dropped.
        self.stop_listing();
        self.more_failed = false;
        self.replace_on_page = false;
        self.search_due = None;
        self.searched.clear();
        self.next_page = t.next_page;
        self.stale = t.stale;
        self.bucket = t.bucket;
        self.versioning = t.versioning;
        self.prefix = t.prefix;
        self.entries = t.entries;
        self.filter = t.filter;
        self.sort = t.sort;
        self.selected = t.selected;
        self.cursor = t.cursor;
        self.anchor = t.cursor;
        self.back = t.back;
        self.forward = t.forward;
        self.view_mode = t.view_mode;
        self.search_scope = t.search_scope;
        self.view.clear();
        self.view_dirty = true;
        self.rename = None;
        self.scroll_to = self.cursor;
        self.inspector.reset_for(None);
        if self.deep_search() {
            self.start_listing(true);
        } else if self.bucket.is_some() {
            self.auto_refresh();
        }
    }

    fn switch_tab(&mut self, i: usize) {
        if i == self.active_tab || i >= self.tabs.len() {
            return;
        }
        let cur = self.take_tab();
        self.tabs[self.active_tab] = Some(cur);
        self.active_tab = i;
        if let Some(t) = self.tabs[i].take() {
            self.put_tab(t);
        }
    }

    /// ⌘T: a new tab, at `location` or where the current tab is.
    fn new_tab(&mut self, location: Option<(String, String)>) {
        let cur = self.take_tab();
        let location = location.or_else(|| cur.bucket.clone().map(|b| (b, cur.prefix.clone())));
        let (sort, mode) = (cur.sort, cur.view_mode);
        self.tabs[self.active_tab] = Some(cur);
        self.active_tab += 1;
        self.tabs.insert(self.active_tab, None);
        self.put_tab(TabState {
            bucket: None,
            versioning: None,
            prefix: String::new(),
            entries: Vec::new(),
            next_page: None,
            stale: false,
            filter: String::new(),
            sort,
            selected: HashSet::new(),
            cursor: None,
            back: Vec::new(),
            forward: Vec::new(),
            view_mode: mode,
            search_scope: SearchScope::Folder,
        });
        if let Some((b, p)) = location {
            self.go_to(b, p, false);
        }
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs.len() <= 1 || i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if i == self.active_tab {
            self.active_tab = i.min(self.tabs.len() - 1);
            if let Some(t) = self.tabs[self.active_tab].take() {
                self.put_tab(t);
            }
        } else if i < self.active_tab {
            self.active_tab -= 1;
        }
    }

    /// Where tab `i` is (bucket, folder) and its title.
    fn tab_info(&self, i: usize) -> (Option<String>, String, String) {
        let (bucket, prefix, filter) = match &self.tabs[i] {
            None => (self.bucket.clone(), self.prefix.clone(), self.filter.clone()),
            Some(t) => (t.bucket.clone(), t.prefix.clone(), t.filter.clone()),
        };
        let title = if !filter.is_empty() {
            format!("Buscando \"{filter}\"")
        } else {
            match &bucket {
                None => "Any Browser".to_string(),
                Some(b) if prefix.is_empty() => b.clone(),
                Some(_) if prefix == trash::PREFIX => "Lixeira".to_string(),
                Some(_) => prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string(),
            }
        };
        (bucket, prefix, title)
    }

    // -- drag and drop ------------------------------------------------------

    /// Items dropped on a folder: moved within a bucket, copied to another one
    /// (holding Alt/Option copies within a bucket too), like Finder.
    fn drop_items(&mut self, items: &DragItems, dst_bucket: String, dst_prefix: String) {
        if self.deny_write() {
            return;
        }
        let Some(session) = self.session.clone() else { return };
        if dst_prefix == trash::PREFIX {
            if items.bucket == dst_bucket {
                self.trash_keys(items.keys.clone());
            }
            return;
        }
        let copy = items.bucket != dst_bucket || self.ctx.input(|i| i.modifiers.alt);
        let pairs: Vec<(String, String)> = items
            .keys
            .iter()
            .filter_map(|k| {
                let name = k.trim_end_matches('/').rsplit('/').next()?;
                let to = format!("{dst_prefix}{name}{}", if k.ends_with('/') { "/" } else { "" });
                let same_bucket = items.bucket == dst_bucket;
                // Already there, or a folder into itself.
                if same_bucket && (to == *k || (k.ends_with('/') && dst_prefix.starts_with(k.as_str()))) {
                    return None;
                }
                Some((k.clone(), to))
            })
            .collect();
        if pairs.is_empty() {
            return;
        }
        if !copy && self.bucket.as_deref() == Some(items.bucket.as_str()) {
            let gone: HashSet<&String> = pairs.iter().map(|p| &p.0).collect();
            self.entries.retain(|e| !gone.contains(&e.key));
            self.selected.clear();
            self.view_dirty = true;
        }
        let place = if dst_prefix.is_empty() {
            dst_bucket.clone()
        } else {
            dst_prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string()
        };
        let n = pairs.len();
        let what = if n == 1 { "1 item".to_string() } else { format!("{n} itens") };
        let msg = if copy { format!("{what} copiado(s) para \"{place}\"") } else { format!("{what} movido(s) para \"{place}\"") };
        let undo = if copy {
            UndoOp::Copy { bucket: dst_bucket.clone(), keys: pairs.iter().map(|p| p.1.clone()).collect() }
        } else {
            UndoOp::Move { src_bucket: items.bucket.clone(), dst_bucket: dst_bucket.clone(), items: pairs.clone() }
        };
        let src_bucket = items.bucket.clone();
        self.job_undo(true, undo, async move {
            for (from, to) in &pairs {
                session.copy_tree(&src_bucket, from, &dst_bucket, to, !copy).await?;
            }
            Ok(msg)
        });
    }

    /// The floating label that follows the pointer while dragging items.
    fn drag_overlay(&mut self, ctx: &egui::Context) {
        let Some(items) = egui::DragAndDrop::payload::<DragItems>(ctx) else { return };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            egui::DragAndDrop::clear_payload(ctx);
            return;
        }
        let Some(pos) = ctx.pointer_latest_pos() else { return };
        let p = theme::palette(ctx);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let label = match items.keys.as_slice() {
            [one] => one.trim_end_matches('/').rsplit('/').next().unwrap_or(one).to_string(),
            many => format!("{} itens", many.len()),
        };
        let copy = ctx.input(|i| i.modifiers.alt);
        egui::Area::new(egui::Id::unique("drag_label"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos + vec2(14.0, 10.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(p.selection)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(10, 4))
                    .shadow(ctx.global_style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if copy {
                                ui.label(RichText::new(icon::PLUS_CIRCLE).font(theme::ic(14.0)).color(Color32::WHITE));
                            }
                            ui.label(RichText::new(label).color(Color32::WHITE));
                        });
                    });
            });
        ctx.request_repaint();
    }

    /// Highlights a drop target and says whether the items were dropped on it.
    fn drop_target(&self, ui: &Ui, resp: &egui::Response, rect: Rect) -> Option<Arc<DragItems>> {
        let p = theme::palette(ui.ctx());
        if resp.dnd_hover_payload::<DragItems>().is_some() {
            ui.painter().rect(rect, CornerRadius::same(6), p.accent.gamma_multiply(0.18), Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
        }
        resp.dnd_release_payload::<DragItems>()
    }

    // -- thumbnails ---------------------------------------------------------

    /// The thumbnail of an image, if it is ready; starts loading it if not.
    fn thumbnail(&mut self, e: &Entry) -> Option<egui::TextureHandle> {
        if !self.show_thumbnails || e.is_dir || e.size == 0 || e.size > THUMB_MAX || !matches!(preview_kind(&e.name), PreviewKind::Image) {
            return None;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return None;
        };
        let id = format!(
            "thumb/{bucket}/{}/{}/{}",
            e.key,
            e.size,
            e.modified.map(|m| m.timestamp()).unwrap_or(0)
        );
        match self.thumbs.get(&id) {
            Some(Thumb::Ready(t)) => return Some(t.clone()),
            Some(_) => return None,
            None => {}
        }
        if self.thumbs.len() > 800 {
            self.thumbs.retain(|_, t| matches!(t, Thumb::Loading));
        }
        self.thumbs.insert(id.clone(), Thumb::Loading);
        let limit = self.thumb_limit.clone();
        let key = e.key.clone();
        let size = e.size;
        self.spawn(async move {
            let result = async {
                let _permit = limit.acquire_owned().await?;
                let (bytes, _) = session.get_bytes(&bucket, &key, size).await?;
                tokio::task::spawn_blocking(move || -> Result<egui::ColorImage> {
                    let img = image::load_from_memory(&bytes)?.thumbnail(THUMB_PX, THUMB_PX).to_rgba8();
                    Ok(egui::ColorImage::from_rgba_unmultiplied(
                        [img.width() as usize, img.height() as usize],
                        img.as_raw(),
                    ))
                })
                .await?
            }
            .await;
            Msg::Thumb { id, result }
        });
        None
    }

    fn toggle_thumbnails(&mut self) {
        self.show_thumbnails = !self.show_thumbnails;
        // Drops the downloads still waiting for their turn. What is already
        // loaded stays, so turning thumbnails back on does not fetch it again.
        self.thumb_limit.close();
        self.thumb_limit = Arc::new(tokio::sync::Semaphore::new(THUMB_DOWNLOADS));
        self.thumbs.retain(|_, t| matches!(t, Thumb::Ready(_)));
        self.save_ui_state();
    }

    fn set_view_mode(&mut self, mode: ViewMode) {
        if self.view_mode != mode {
            self.view_mode = mode;
            self.rename = None;
            self.scroll_to = self.cursor;
            self.save_ui_state();
        }
    }

    fn start_sync_plan(&mut self) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let Some(s) = &mut self.sync else { return };
        if s.local.trim().is_empty() {
            s.error = Some("Escolha uma pasta do computador.".into());
            return;
        }
        let local = PathBuf::from(s.local.trim());
        if !local.is_dir() {
            if s.direction == SyncDirection::RemoteToLocal {
                if let Err(e) = std::fs::create_dir_all(&local) {
                    s.error = Some(format!("Não foi possível criar a pasta: {e}"));
                    return;
                }
            } else {
                s.error = Some("Essa pasta não existe.".into());
                return;
            }
        }
        s.planning = true;
        s.plan = None;
        s.error = None;
        let (direction, delete_extra) = (s.direction, s.delete_extra);
        let prefix = self.prefix.clone();
        self.spawn(async move {
            Msg::SyncPlan(sync::plan(&session, &bucket, &prefix, &local, direction, delete_extra).await)
        });
    }

    fn run_sync(&mut self) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let Some(plan) = self.sync.take().and_then(|s| s.plan) else {
            return;
        };
        let mut delete_remote = Vec::new();
        let mut delete_local = Vec::new();
        let mut transfers = 0;
        for a in plan {
            match a.kind {
                ActionKind::Upload => {
                    transfers += 1;
                    self.transfers.enqueue(session.clone(), Direction::Upload, bucket.clone(), a.key, a.local, a.size, None, false)
                }
                ActionKind::Download => {
                    transfers += 1;
                    self.transfers.enqueue(
                        session.clone(),
                        Direction::Download,
                        bucket.clone(),
                        a.key,
                        a.local,
                        a.size,
                        a.remote_mtime,
                        false,
                    )
                }
                ActionKind::DeleteRemote => delete_remote.push(a.key),
                ActionKind::DeleteLocal => delete_local.push(a.local),
            }
        }
        if !delete_remote.is_empty() || !delete_local.is_empty() {
            self.job(true, false, async move {
                let mut n = 0;
                if !delete_remote.is_empty() {
                    n += session.delete_keys(&bucket, &delete_remote).await?;
                }
                for p in delete_local {
                    if tokio::fs::remove_file(&p).await.is_ok() {
                        n += 1;
                    }
                }
                Ok(format!("Sincronização: {n} item(ns) apagados"))
            });
        }
        if transfers > 0 {
            self.toast_info(format!("Sincronizando {transfers} arquivo(s)"));
        }
    }

    fn run_confirmed(&mut self, action: ConfirmAction) {
        if let ConfirmAction::RemoveAccount(id) = &action {
            self.remove_account(id);
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        match action {
            ConfirmAction::EmptyTrash(bucket) => {
                if self.in_trash() {
                    self.entries.clear();
                    self.view_dirty = true;
                    self.rebuild_view();
                }
                self.job(true, false, async move {
                    session.delete_keys(&bucket, &[trash::PREFIX.to_string()]).await?;
                    Ok("Lixeira esvaziada".into())
                });
            }
            ConfirmAction::DeleteKeys { bucket, keys } => {
                // Remove from the list right away so the UI feels instant.
                let gone: HashSet<&String> = keys.iter().collect();
                self.entries.retain(|e| {
                    !gone.contains(&e.key) && !trash::item_folder(&e.key).is_some_and(|f| gone.contains(&f))
                });
                self.selected.clear();
                self.view_dirty = true;
                self.rebuild_view();
                self.job(true, false, async move {
                    let n = session.delete_keys(&bucket, &keys).await?;
                    Ok(match n {
                        1 => "1 item apagado".into(),
                        n => format!("{n} itens apagados"),
                    })
                });
            }
            ConfirmAction::DeleteBucket(name) => {
                if self.bucket.as_deref() == Some(name.as_str()) {
                    self.bucket = None;
                    self.entries.clear();
                    self.view.clear();
                    self.view_dirty = true;
                }
                self.job(false, true, async move {
                    session.delete_bucket(&name).await?;
                    Ok(format!("Bucket \"{name}\" apagado"))
                });
            }
            ConfirmAction::DeleteVersion { bucket, key, version } => {
                self.inspector.versions = None;
                self.inspector.versions_loading = true;
                let tx = self.tx.clone();
                let ctx = self.ctx.clone();
                self.job(true, false, async move {
                    let r = session.delete_version(&bucket, &key, &version).await;
                    let _ = tx.send(Msg::Versions {
                        result: session.versions(&bucket, &key).await,
                        key,
                    });
                    ctx.request_repaint();
                    r?;
                    Ok("Versão apagada".to_string())
                });
            }
            ConfirmAction::RunSync => self.run_sync(),
            ConfirmAction::RemoveAccount(_) => {} // handled above
        }
    }

    fn run_input(&mut self, action: InputAction, value: String) {
        let value = value.trim().to_string();
        if value.is_empty() {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        match action {
            InputAction::NewBucket => {
                let name = value.clone();
                self.job(false, true, async move {
                    session.create_bucket(&name).await?;
                    Ok(format!("Bucket \"{name}\" criado"))
                });
            }
            InputAction::NewFolder => {
                let Some(bucket) = self.bucket.clone() else {
                    return;
                };
                let key = format!("{}{}/", self.prefix, value.trim_matches('/'));
                // Show and select it immediately, like Finder.
                if !self.entries.iter().any(|e| e.key == key) {
                    self.entries.push(Entry {
                        name: value.trim_matches('/').to_string(),
                        key: key.clone(),
                        is_dir: true,
                        size: 0,
                        modified: None,
                    });
                    self.view_dirty = true;
                }
                self.selected.clear();
                self.selected.insert(key.clone());
                self.cursor = None;
                let undo = UndoOp::NewFolder { bucket: bucket.clone(), key: key.clone() };
                self.job_undo(true, undo, async move {
                    session.create_folder(&bucket, &key).await?;
                    Ok(String::new())
                });
            }
        }
    }

    fn new_folder(&mut self) {
        if self.deny_write() {
            return;
        }
        if self.bucket.is_none() || self.in_trash() {
            return;
        }
        let mut name = "Nova pasta".to_string();
        let mut i = 2;
        while self.entries.iter().any(|e| e.is_dir && e.name == name) {
            name = format!("Nova pasta {i}");
            i += 1;
        }
        self.input = Some(Input {
            title: "Nova pasta".into(),
            message: format!("Criar uma pasta em {}.", self.location_label()),
            value: name,
            button: "Criar".into(),
            action: InputAction::NewFolder,
            focus: true,
        });
    }

    fn location_label(&self) -> String {
        match &self.bucket {
            Some(b) if self.prefix.is_empty() => format!("\"{b}\""),
            Some(_) => format!("\"{}\"", self.prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default()),
            None => String::new(),
        }
    }

    fn set_versioning(&mut self, enable: bool) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(name)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let previous = self.versioning.clone();
        self.versioning = Some(if enable { "Enabled" } else { "Suspended" }.into());
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.job(false, false, async move {
            let r = session.set_versioning(&name, enable).await;
            if r.is_err() {
                let _ = tx.send(Msg::Versioning {
                    bucket: name.clone(),
                    result: previous.ok_or_else(|| anyhow::anyhow!("")),
                });
                ctx.request_repaint();
            }
            r?;
            Ok(if enable {
                "Versionamento ativado".into()
            } else {
                "Versionamento suspenso".into()
            })
        });
    }

    fn open_sync_sheet(&mut self) {
        if self.bucket.is_some() {
            self.sync = Some(SyncSheet {
                local: String::new(),
                direction: if self.read_only() { SyncDirection::RemoteToLocal } else { SyncDirection::LocalToRemote },
                delete_extra: false,
                planning: false,
                plan: None,
                error: None,
            });
        }
    }

    fn demo_tick(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.demo.take() else { return };
        ctx.request_repaint_after(Duration::from_millis(50));
        let settled = !self.listing && !self.buckets_loading && self.busy == 0;
        match d.step {
            0 if settled && !self.buckets.is_empty() => {
                if let Some(b) = d.bucket.clone() {
                    self.go_to(b, d.prefix.clone(), false);
                }
                d.step = 1;
            }
            0 if d.at.elapsed() > Duration::from_secs(4) => d.step = 1,
            1 if settled => {
                if let Some(name) = &d.select {
                    for n in name.split('|') {
                        if let Some(e) = self.entries.iter().find(|e| e.name == n) {
                            self.selected.insert(e.key.clone());
                        }
                    }
                    self.view_dirty = true;
                    self.rebuild_view();
                    self.cursor = self.view.iter().position(|&i| self.selected.contains(&self.entries[i].key));
                    self.anchor = self.cursor;
                }
                match d.view.as_deref() {
                    Some("icons") => self.view_mode = ViewMode::Icons,
                    Some("gallery") => self.view_mode = ViewMode::Gallery,
                    _ => {}
                }
                if let Some(q) = d.search.clone() {
                    self.search_scope = SearchScope::Bucket;
                    self.filter = q;
                    self.start_listing(false);
                }
                if d.show.contains("tabs") {
                    let b = self.bucket.clone();
                    self.new_tab(Some(("relatorios".into(), String::new())));
                    if let Some(b) = b {
                        self.new_tab(Some((b, trash::PREFIX.into())));
                    }
                    self.switch_tab(0);
                }
                if d.show.contains("undo") {
                    self.toast_undo("2 itens movidos para a Lixeira");
                }
                if d.show.contains("trash") {
                    // Put the selection in the trash, then open it.
                    self.trash_selected();
                    d.step = 10;
                    self.demo = Some(d);
                    return;
                }
                let sel = self.selected_entries();
                if d.show.contains("quicklook") {
                    if let Some(e) = sel.first() {
                        self.open_quicklook(e);
                    }
                }
                if d.show.contains("accounts") {
                    self.open_accounts_sheet();
                }
                if d.show.contains("nothumbs") {
                    self.toggle_thumbnails();
                }
                if d.show.contains("disconnected") {
                    self.disconnect();
                }
                if d.show.contains("confirm") {
                    self.ask_delete_selected();
                }
                if d.show.contains("share") {
                    if let Some(e) = sel.first() {
                        self.open_share(e);
                    }
                }
                if d.show.contains("sync") {
                    self.open_sync_sheet();
                }
                if d.show.contains("toast") {
                    self.toast_ok("3 itens copiados");
                }
                if d.show.contains("transfers") {
                    // Some long-running downloads to show progress.
                    if let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) {
                        for e in self.entries.iter().filter(|e| !e.is_dir).take(4) {
                            self.transfers.enqueue(session.clone(), Direction::Download, bucket.clone(), e.key.clone(), std::env::temp_dir().join("any-browser-demo").join(&e.name), e.size, None, false);
                        }
                    }
                }
                d.step = 2;
                d.at = Instant::now();
            }
            2 if d.at.elapsed() > Duration::from_millis(if d.show.contains("transfers") { 150 } else { 1400 }) => {
                if d.show.contains("transfers") {
                    egui::Popup::open_id(ctx, egui::Id::unique("transfers_popup"));
                }
                d.step = 3;
                d.at = Instant::now();
            }
            3 if d.at.elapsed() > Duration::from_millis(500) => {
                if let Some(path) = d.screenshot.clone() {
                    let c = ctx.clone();
                    ctx.request_screenshot(move |img| {
                        let (w, h) = (img.width() as u32, img.height() as u32);
                        if let Some(buf) = image::RgbaImage::from_raw(w, h, img.as_raw().to_vec()) {
                            let _ = buf.save(&path);
                        }
                        c.send_viewport_cmd(egui::ViewportCommand::Close);
                    });
                }
                d.step = 4;
                d.at = Instant::now();
            }
            10 if settled => {
                if let Some(b) = self.bucket.clone() {
                    self.go_to(b, trash::PREFIX.into(), true);
                }
                d.step = 2;
                d.at = Instant::now();
            }
            // Safety net so a demo run never lingers.
            4 if d.screenshot.is_some() && d.at.elapsed() > Duration::from_secs(4) => std::process::exit(0),
            _ => {}
        }
        self.demo = Some(d);
    }

    // -- toolbar ------------------------------------------------------------

    fn toolbar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let sel = self.selected_entries();
        let n_sel = sel.len();
        let single_file = n_sel == 1 && !sel[0].is_dir;
        let has_bucket = self.bucket.is_some();
        let in_trash = self.in_trash();
        // Things you can add to a folder (not to the trash).
        let ro = self.read_only();
        let can_add = has_bucket && !in_trash && !ro;

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if theme::tool_button_sized(ui, icon::SIDEBAR_SIMPLE, "Mostrar/ocultar barra lateral", true, false).clicked() {
                self.show_sidebar = !self.show_sidebar;
                self.save_ui_state();
            }
            ui.add_space(10.0);
            if theme::tool_button(ui, icon::CARET_LEFT, &format!("Voltar  {}", sc(true, false, "[")), !self.back.is_empty()).clicked() {
                self.go_back();
            }
            if theme::tool_button(ui, icon::CARET_RIGHT, &format!("Avançar  {}", sc(true, false, "]")), !self.forward.is_empty()).clicked() {
                self.go_forward();
            }
            ui.add_space(10.0);

            // Title: the current folder.
            let title = match &self.bucket {
                None => self
                    .account
                    .and_then(|i| self.accounts.get(i))
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| "Any Browser".into()),
                Some(b) if self.prefix.is_empty() => b.clone(),
                Some(_) if in_trash => "Lixeira".to_string(),
                Some(_) => self.prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string(),
            };
            let title_resp = ui.add(
                egui::Label::new(RichText::new(title).font(theme::semibold(15.0)).color(p.text))
                    .truncate()
                    .sense(Sense::click()),
            );
            if has_bucket {
                title_resp.context_menu(|ui| self.path_menu(ui));
            }
            if ro {
                ui.add_space(6.0);
                ui.label(RichText::new(icon::LOCK_SIMPLE).font(theme::ic(14.0)).color(p.secondary))
                    .on_hover_text("Somente leitura: dá para ver e baixar, sem alterar nada");
            }
            if self.listing || self.busy > 0 {
                ui.add_space(6.0);
                ui.add(egui::Spinner::new().size(12.0).color(p.tertiary));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let mut q = self.filter.clone();
                let r = theme::search_field(ui, &mut q, if in_trash { "Buscar na Lixeira" } else { "Buscar" }, 200.0);
                if self.focus_search {
                    r.request_focus();
                    self.focus_search = false;
                }
                if q != self.filter {
                    self.filter = q;
                    self.on_filter_changed();
                }
                if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.filter.clear();
                    self.on_filter_changed();
                    r.surrender_focus();
                }
                ui.add_space(12.0);

                self.transfers_button(ui);
                if theme::tool_button_sized(ui, icon::INFO, &format!("Informações  {}", sc(true, false, "I")), true, self.show_inspector).clicked() {
                    self.show_inspector = !self.show_inspector;
                    self.save_ui_state();
                }
                let more = theme::tool_button(ui, icon::DOTS_THREE_CIRCLE, "Mais ações", has_bucket);
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(220.0);
                    self.actions_menu(ui, &sel);
                    ui.separator();
                    let check = if self.show_thumbnails { "✓" } else { "   " };
                    if menu_item(ui, &format!("{check}  Miniaturas das imagens"), None) {
                        self.toggle_thumbnails();
                    }
                });
                ui.add_space(6.0);
                let trash_tip = if in_trash {
                    "Apagar para sempre…".to_string()
                } else {
                    format!("Mover para a Lixeira  {}", sc(true, false, "⌫"))
                };
                if theme::tool_button(ui, icon::TRASH, &trash_tip, n_sel > 0 && !ro).clicked() {
                    self.trash_selected();
                }
                if theme::tool_button(ui, icon::LINK, "Copiar link de compartilhamento…", single_file).clicked() {
                    if let Some(e) = sel.first() {
                        self.open_share(e);
                    }
                }
                ui.add_space(6.0);
                if theme::tool_button(ui, icon::TRAY_ARROW_DOWN, "Baixar", n_sel > 0).clicked() {
                    self.download_selected();
                }
                let up = theme::tool_button(ui, icon::TRAY_ARROW_UP, "Enviar", can_add);
                egui::Popup::menu(&up).show(|ui| {
                    ui.set_min_width(180.0);
                    if menu_item(ui, "Enviar arquivos…", Some(sc(true, true, "U"))) {
                        self.pick_and_upload_files();
                    }
                    if menu_item(ui, "Enviar pasta…", None) {
                        self.pick_and_upload_folder();
                    }
                });
                if theme::tool_button(ui, icon::FOLDER_PLUS, &format!("Nova pasta  {}", sc(true, true, "N")), can_add).clicked() {
                    self.new_folder();
                }
                ui.add_space(10.0);
                let mut mode = self.view_mode;
                let tips = [
                    format!("Lista  {}", sc(true, false, "1")),
                    format!("Ícones  {}", sc(true, false, "2")),
                    format!("Galeria  {}", sc(true, false, "3")),
                ];
                if theme::icon_segmented(
                    ui,
                    &mut mode,
                    &[
                        (ViewMode::List, icon::LIST, tips[0].as_str()),
                        (ViewMode::Icons, icon::SQUARES_FOUR, tips[1].as_str()),
                        (ViewMode::Gallery, icon::SLIDESHOW, tips[2].as_str()),
                    ],
                ) {
                    self.set_view_mode(mode);
                }
            });
        });
    }

    /// Finder-style tabs, shown when there is more than one.
    fn tab_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let full = ui.max_rect();
        let plus_w = 32.0;
        let n = self.tabs.len();
        let w = (full.width() - plus_w) / n as f32;
        let track = if p.dark { Color32::from_rgb(30, 30, 32) } else { Color32::from_rgb(222, 222, 226) };
        ui.painter().rect_filled(full, CornerRadius::ZERO, track);
        let mut switch = None;
        let mut close = None;
        let mut dropped = None;
        for i in 0..n {
            let r = Rect::from_min_size(pos2(full.left() + i as f32 * w, full.top()), vec2(w, full.height()));
            let resp = ui.interact(r, ui.scope_id().with(("tab", i)), Sense::click());
            let active = i == self.active_tab;
            let fill = if active {
                p.toolbar
            } else if resp.hovered() {
                theme::blend(track, p.hover)
            } else {
                track
            };
            ui.painter().rect_filled(r, CornerRadius::ZERO, fill);
            if i + 1 < n {
                ui.painter().vline(r.right(), r.y_range().shrink(6.0), Stroke::new(1.0, p.separator));
            }
            let (bucket, prefix, title) = self.tab_info(i);
            let galley = {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    title.clone(),
                    if active { theme::semibold(12.0) } else { FontId::proportional(12.0) },
                    if active { p.text } else { p.secondary },
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(w - 60.0);
                ui.ctx().fonts_mut(|f| f.layout_job(job))
            };
            ui.painter().galley(r.center() - galley.size() / 2.0, galley, p.text);
            // Close button on the left, shown on hover like Finder.
            if resp.hovered() || active {
                let cr = Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(18.0, 18.0));
                let cresp = ui.interact(cr, ui.scope_id().with(("tab_close", i)), Sense::click());
                if cresp.hovered() {
                    ui.painter().rect_filled(cr, CornerRadius::same(4), p.hover);
                }
                if resp.hovered() || cresp.hovered() {
                    ui.painter().text(cr.center(), Align2::CENTER_CENTER, icon::X, theme::ic(11.0), p.secondary);
                }
                if cresp.on_hover_text(format!("Fechar aba  {}", sc(true, false, "W"))).clicked() {
                    close = Some(i);
                }
            }
            if resp.clicked() {
                switch = Some(i);
            }
            if resp.middle_clicked() {
                close = Some(i);
            }
            // Items dropped on a tab go to that tab's folder.
            if let Some(b) = bucket {
                if prefix != trash::PREFIX {
                    if let Some(items) = self.drop_target(ui, &resp, r.shrink(2.0)) {
                        dropped = Some((items, b, prefix));
                    }
                }
            }
        }
        let pr = Rect::from_min_max(pos2(full.right() - plus_w, full.top()), full.max);
        let presp = ui.interact(pr, ui.scope_id().with("tab_plus"), Sense::click());
        if presp.hovered() {
            ui.painter().rect_filled(pr.shrink(4.0), CornerRadius::same(5), p.hover);
        }
        ui.painter().text(pr.center(), Align2::CENTER_CENTER, icon::PLUS, theme::ic(14.0), p.secondary);
        if presp.on_hover_text(format!("Nova aba  {}", sc(true, false, "T"))).clicked() {
            self.new_tab(None);
        }
        ui.painter().hline(full.x_range(), full.bottom() - 0.5, Stroke::new(1.0, p.separator));
        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = switch {
            self.switch_tab(i);
        }
        if let Some((items, b, prefix)) = dropped {
            self.drop_items(&items, b, prefix);
        }
    }

    fn transfers_button(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let list = self.transfers.snapshot();
        let active: Vec<_> = list.iter().filter(|t| !t.status().finished()).collect();
        let all_paused = !active.is_empty() && active.iter().all(|t| t.status() == Status::Paused);
        let (total, done) = active.iter().fold((0u64, 0u64), |(a, b), t| {
            (
                a + t.total.load(std::sync::atomic::Ordering::Relaxed),
                b + t.done.load(std::sync::atomic::Ordering::Relaxed),
            )
        });
        let failed = list.iter().any(|t| matches!(t.status(), Status::Failed(_)));
        let resp = theme::tool_button(ui, if active.is_empty() { icon::ARROW_CIRCLE_DOWN } else { "" }, "Transferências", true);
        if !active.is_empty() {
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            let color = if all_paused { p.tertiary } else { p.accent };
            theme::ring(ui.painter(), resp.rect.center(), 8.0, frac, color, p.separator);
            if !all_paused {
                ui.ctx().request_repaint_after(Duration::from_millis(120));
            }
        }
        if failed {
            ui.painter().circle_filled(resp.rect.right_top() + vec2(-6.0, 6.0), 3.5, p.danger);
        }
        egui::Popup::from_toggle_button_response(&resp)
            .id(egui::Id::unique("transfers_popup"))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(380.0)
            .show(|ui| self.transfers_popover(ui));
    }

    fn transfers_popover(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let list = self.transfers.snapshot();
        ui.set_width(380.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Transferências").font(theme::semibold(13.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let finished = list.iter().any(|t| t.status().finished());
                if ui.add_enabled(finished, egui::Button::new("Limpar").small()).clicked() {
                    self.transfers.clear_finished();
                }
                if list.iter().any(|t| t.status().active())
                    && ui.add(egui::Button::new("Pausar tudo").small()).clicked()
                {
                    self.transfers.pause_all();
                }
                if list.iter().any(|t| t.status() == Status::Paused)
                    && ui.add(egui::Button::new("Retomar tudo").small()).clicked()
                {
                    self.transfers.resume_all();
                }
            });
        });
        theme::separator(ui);
        if list.is_empty() {
            ui.add_space(18.0);
            ui.vertical_centered(|ui| {
                theme::big_icon(ui, icon::ARROW_CIRCLE_DOWN, 28.0, p.tertiary);
                ui.label(RichText::new("Nenhuma transferência").color(p.secondary));
            });
            ui.add_space(18.0);
            return;
        }
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for t in list.iter().rev() {
                let status = t.status();
                let name = t.key.rsplit('/').next().unwrap_or(&t.key);
                let done = t.done.load(std::sync::atomic::Ordering::Relaxed);
                let total = t.total.load(std::sync::atomic::Ordering::Relaxed);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (g, c) = theme::file_glyph(name);
                    ui.label(RichText::new(g).font(theme::ic(24.0)).color(c.unwrap_or(p.secondary)));
                    ui.vertical(|ui| {
                        ui.set_width(270.0);
                        ui.add(egui::Label::new(RichText::new(name).color(p.text)).truncate())
                            .on_hover_text(format!("{}/{}\n{}", t.bucket, t.key, t.local.display()));
                        match &status {
                            Status::Running | Status::Queued | Status::Paused | Status::Retrying(_) => {
                                let paused = status == Status::Paused;
                                theme::progress(ui, t.fraction(), 270.0, if paused { p.tertiary } else { p.accent });
                                let detail = if status == Status::Queued {
                                    "Aguardando…".to_string()
                                } else if paused && t.blocked() {
                                    "Pausado — a conta está em somente leitura".to_string()
                                } else if paused {
                                    format!("Pausado — {} de {}", fmt_size(done), fmt_size(total))
                                } else if let Status::Retrying(n) = status {
                                    format!("Falha na conexão — tentando de novo ({n} de 5)…")
                                } else {
                                    let speed = t.speed();
                                    let eta = if speed > 1.0 && total > done {
                                        format!(" — falta {}", fmt_eta((total - done) as f64 / speed))
                                    } else {
                                        String::new()
                                    };
                                    format!("{} de {} ({}/s){eta}", fmt_size(done), fmt_size(total), fmt_size(speed as u64))
                                };
                                ui.label(RichText::new(detail).small().color(p.secondary));
                            }
                            Status::Done => {
                                let verb = if t.direction == Direction::Upload { "Enviado" } else { "Baixado" };
                                ui.label(RichText::new(format!("{verb} — {}", fmt_size(total))).small().color(p.secondary));
                            }
                            Status::Cancelled => {
                                ui.label(RichText::new("Cancelado").small().color(p.secondary));
                            }
                            Status::Failed(e) => {
                                ui.add(egui::Label::new(RichText::new(e).small().color(p.danger)).truncate())
                                    .on_hover_text(e);
                            }
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if !status.finished() {
                            if theme::tool_button(ui, icon::X_CIRCLE, "Cancelar", true).clicked() {
                                self.transfers.cancel(t);
                            }
                            if status == Status::Paused {
                                if theme::tool_button(ui, icon::PLAY_CIRCLE, "Retomar", !t.blocked()).clicked() {
                                    self.transfers.resume(t);
                                }
                            } else if theme::tool_button(ui, icon::PAUSE_CIRCLE, "Pausar", true).clicked() {
                                self.transfers.pause(t);
                            }
                        } else if matches!(status, Status::Failed(_) | Status::Cancelled) {
                            if theme::tool_button(ui, icon::X, "Remover da lista", true).clicked() {
                                self.transfers.remove(t);
                            }
                            if theme::tool_button(ui, icon::ARROW_CLOCKWISE, "Tentar de novo", true).clicked() {
                                self.transfers.retry(t);
                            }
                        } else if t.direction == Direction::Download
                            && status == Status::Done
                            && theme::tool_button(ui, icon::MAGNIFYING_GLASS, "Mostrar no gerenciador de arquivos", true).clicked()
                        {
                            if let Some(dir) = t.local.parent() {
                                let _ = open::that_detached(dir);
                            }
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });
    }

    /// The "⋯" menu and the list's context menu share these items.
    fn actions_menu(&mut self, ui: &mut Ui, sel: &[Entry]) {
        let n = sel.len();
        let single = n == 1;
        let single_file = single && !sel[0].is_dir;
        let p = theme::palette(ui.ctx());
        let ro = self.read_only();
        if self.in_trash() {
            if n > 0 && !ro && menu_item(ui, "Pôr de volta", None) {
                self.put_back_selected();
            }
            if single_file && menu_item(ui, "Visualização Rápida", Some("Espaço".into())) {
                self.open_quicklook(&sel[0]);
            }
            if ro {
                return;
            }
            if n > 0 {
                ui.separator();
                if ui.add(egui::Button::new(RichText::new("Apagar para sempre…").color(p.danger)).frame(false)).clicked() {
                    self.ask_delete_selected();
                    ui.close();
                }
            }
            if !self.entries.is_empty() && menu_item(ui, "Esvaziar Lixeira…", None) {
                self.ask_empty_trash();
            }
            return;
        }
        if let Some(op) = self.undo.last().filter(|_| !ro) {
            if menu_item(ui, op.label(), Some(sc(true, false, "Z"))) {
                self.undo_last();
            }
            ui.separator();
        }
        if single && menu_item(ui, "Abrir", Some(sc(true, false, "O"))) {
            self.open_entry(sel[0].clone());
        }
        if single && sel[0].is_dir && menu_item(ui, "Abrir em nova aba", None) {
            if let Some(b) = self.bucket.clone() {
                self.new_tab(Some((b, sel[0].key.clone())));
            }
        }
        if single && self.deep_search() && menu_item(ui, "Mostrar na pasta", None) {
            self.reveal(&sel[0]);
        }
        if single_file && menu_item(ui, "Visualização Rápida", Some("Espaço".into())) {
            self.open_quicklook(&sel[0]);
        }
        if n > 0 && menu_item(ui, "Baixar…", None) {
            self.download_selected();
        }
        if n > 0 && !ro {
            ui.separator();
        }
        if single && !ro && menu_item(ui, "Renomear", Some(enter_label())) {
            self.start_rename();
        }
        if n > 0 && !ro && menu_item(ui, "Copiar", Some(sc(true, false, "C"))) {
            self.copy_selected(false);
        }
        if n > 0 && !ro && menu_item(ui, "Recortar", Some(sc(true, false, "X"))) {
            self.copy_selected(true);
        }
        if self.clip.is_some() {
            let label = match &self.clip {
                Some(c) if c.cut => format!("Mover {} item(ns) para cá", c.keys.len()),
                Some(c) => format!("Colar {} item(ns)", c.keys.len()),
                None => String::new(),
            };
            if menu_item(ui, &label, Some(sc(true, false, "V"))) {
                self.paste();
            }
        }
        if single_file {
            ui.separator();
            if menu_item(ui, "Copiar link de compartilhamento…", None) {
                self.open_share(&sel[0]);
            }
            if menu_item(ui, "Obter informações", Some(sc(true, false, "I"))) {
                self.show_inspector = true;
                self.save_ui_state();
            }
        }
        if single && menu_item(ui, "Copiar caminho", Some(sc(true, true, "C"))) {
            self.ctx.copy_text(sel[0].key.clone());
            self.toast_info("Caminho copiado");
        }
        if n > 0 || !ro {
            ui.separator();
        }
        if !ro && menu_item(ui, "Nova pasta", Some(sc(true, true, "N"))) {
            self.new_folder();
        }
        if !ro && menu_item(ui, "Enviar arquivos…", Some(sc(true, true, "U"))) {
            self.pick_and_upload_files();
        }
        if menu_item(ui, "Sincronizar pasta…", None) {
            self.open_sync_sheet();
        }
        if n > 0 && !ro {
            ui.separator();
            if menu_item(ui, "Mover para a Lixeira", Some(delete_label())) {
                self.trash_selected();
            }
            if ui
                .add(egui::Button::new(RichText::new("Apagar para sempre…").color(p.danger)).frame(false))
                .clicked()
            {
                self.ask_delete_selected();
                ui.close();
            }
        }
    }

    fn path_menu(&mut self, ui: &mut Ui) {
        let Some(bucket) = self.bucket.clone() else { return };
        let mut acc = String::new();
        let mut items = vec![(bucket.clone(), String::new())];
        for seg in self.prefix.split('/').filter(|s| !s.is_empty()) {
            acc.push_str(seg);
            acc.push('/');
            items.push((seg.to_string(), acc.clone()));
        }
        for (label, prefix) in items.into_iter().rev() {
            if ui.add(egui::Button::new(label.as_str()).frame(false)).clicked() {
                self.navigate(prefix);
                ui.close();
            }
        }
    }

    // -- sidebar ------------------------------------------------------------

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        ui.add_space(8.0);
        theme::section_header(ui, "Conta");
        let current = self.account.and_then(|i| self.accounts.get(i)).cloned();
        let label = match &current {
            Some(a) => a.name.clone(),
            None if self.accounts.is_empty() => "Adicionar conta…".into(),
            None => "Escolher conta…".into(),
        };
        let glyph = match &current {
            Some(a) if a.read_only => icon::LOCK_SIMPLE,
            Some(_) => icon::CLOUD,
            None => icon::CLOUD_SLASH,
        };
        let resp = theme::sidebar_item(ui, glyph, None, &label, false);
        {
            // Chevron to show this opens a menu.
            ui.painter().text(
                pos2(resp.rect.right() - 12.0, resp.rect.center().y),
                Align2::CENTER_CENTER,
                icon::CARET_UP_DOWN,
                theme::ic(12.0),
                p.tertiary,
            );
        }
        if self.accounts.is_empty() {
            if resp.clicked() {
                self.open_accounts_sheet();
            }
        } else {
            let mut chosen = None;
            let mut manage = false;
            let (mut reconnect, mut disconnect, mut toggle, mut remove) = (false, false, false, false);
            egui::Popup::menu(&resp).show(|ui| {
                ui.set_min_width(resp.rect.width().max(200.0));
                for (i, a) in self.accounts.iter().enumerate() {
                    let check = if self.account == Some(i) { "✓" } else { "   " };
                    if ui
                        .add(egui::Button::new(format!("{check}  {}", a.name)).frame(false))
                        .clicked()
                    {
                        chosen = Some(i);
                        ui.close();
                    }
                }
                ui.separator();
                if let Some(a) = &current {
                    let check = if a.read_only { "✓" } else { "   " };
                    toggle = menu_item(ui, &format!("{check}  Somente leitura"), None);
                    ui.separator();
                    reconnect = menu_item(ui, "Reconectar", None);
                    disconnect = menu_item(ui, "Desconectar", None);
                    remove = menu_item(ui, "Remover conta…", None);
                    ui.separator();
                }
                if menu_item(ui, "Gerenciar contas…", Some(sc(true, false, ","))) {
                    manage = true;
                }
            });
            if let Some(i) = chosen {
                if Some(i) != self.account {
                    self.connect(i);
                }
            }
            if manage {
                self.open_accounts_sheet();
            }
            if toggle {
                self.toggle_read_only();
            }
            if reconnect {
                self.reconnect();
            }
            if disconnect {
                self.disconnect();
            }
            if let Some(i) = self.account.filter(|_| remove) {
                self.ask_remove_account(i);
            }
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            theme::section_header(ui, "Buckets");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.session.is_some() {
                    if !self.read_only() && ui
                        .add(egui::Button::new(RichText::new(icon::PLUS).font(theme::ic(14.0)).color(p.secondary)).frame(false))
                        .on_hover_text("Novo bucket")
                        .clicked()
                    {
                        self.input = Some(Input {
                            title: "Novo bucket".into(),
                            message: "Nomes de bucket usam letras minúsculas, números, pontos e hífens.".into(),
                            value: String::new(),
                            button: "Criar".into(),
                            action: InputAction::NewBucket,
                            focus: true,
                        });
                    }
                    if self.buckets_loading {
                        ui.add(egui::Spinner::new().size(10.0).color(p.tertiary));
                    }
                }
            });
        });
        if self.session.is_none() {
            ui.label(RichText::new("Nenhuma conta conectada").small().color(p.tertiary));
            return;
        }
        if self.buckets.len() > 8 {
            ui.add_space(2.0);
            theme::search_field(ui, &mut self.bucket_filter, "Filtrar", ui.available_width());
            ui.add_space(4.0);
        }
        if let Some(e) = &self.connection_error {
            ui.label(RichText::new("Não foi possível conectar").small().color(p.danger)).on_hover_text(e);
            if !self.buckets_loading && ui.link(RichText::new("Tentar de novo").small()).clicked() {
                self.reconnect();
            }
        } else if !self.buckets_loading && self.buckets.is_empty() {
            ui.label(RichText::new("Nenhum bucket").small().color(p.tertiary));
        }
        let filter = self.bucket_filter.to_lowercase();
        let ro = self.read_only();
        let mut open = None;
        let mut delete = None;
        let mut go_trash = false;
        let mut empty_trash = false;
        let mut dropped: Option<(Arc<DragItems>, String, String)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for b in &self.buckets {
                if !filter.is_empty() && !b.name.to_lowercase().contains(&filter) {
                    continue;
                }
                let selected = self.bucket.as_deref() == Some(b.name.as_str());
                let resp = theme::sidebar_item(ui, icon::HARD_DRIVES, None, &b.name, selected);
                if resp.clicked() {
                    open = Some(b.name.clone());
                }
                if let Some(items) = self.drop_target(ui, &resp, resp.rect) {
                    dropped = Some((items, b.name.clone(), String::new()));
                }
                let resp = match b.created {
                    Some(c) => resp.on_hover_text(format!(
                        "{}\nCriado em {}",
                        b.name,
                        c.with_timezone(&chrono::Local).format("%d/%m/%Y")
                    )),
                    None => resp,
                };
                resp.context_menu(|ui| {
                    ui.set_min_width(180.0);
                    if menu_item(ui, "Abrir", None) {
                        open = Some(b.name.clone());
                    }
                    if menu_item(ui, "Copiar nome", None) {
                        ui.ctx().copy_text(b.name.clone());
                    }
                    if ro {
                        return;
                    }
                    ui.separator();
                    if ui
                        .add(egui::Button::new(RichText::new("Apagar bucket…").color(p.danger)).frame(false))
                        .clicked()
                    {
                        delete = Some(b.name.clone());
                        ui.close();
                    }
                });
            }
            if let Some(b) = self.bucket.clone() {
                ui.add_space(12.0);
                theme::section_header(ui, "Locais");
                let in_trash = self.in_trash();
                let resp = theme::sidebar_item(ui, icon::TRASH, Some(p.secondary), "Lixeira", in_trash)
                    .on_hover_text(format!("Itens apagados de \"{b}\""));
                if let Some(items) = self.drop_target(ui, &resp, resp.rect) {
                    dropped = Some((items, b.clone(), trash::PREFIX.to_string()));
                }
                if resp.clicked() && !in_trash {
                    go_trash = true;
                }
                resp.context_menu(|ui| {
                    if menu_item(ui, "Abrir", None) {
                        go_trash = true;
                    }
                    if !ro && menu_item(ui, "Esvaziar Lixeira…", None) {
                        empty_trash = true;
                    }
                });
            }
        });
        if go_trash {
            if let Some(b) = self.bucket.clone() {
                self.go_to(b, trash::PREFIX.to_string(), true);
            }
        }
        if empty_trash {
            self.ask_empty_trash();
        }
        if let Some((items, bucket, prefix)) = dropped {
            self.drop_items(&items, bucket, prefix);
        }
        if let Some(name) = open {
            if self.bucket.as_deref() != Some(name.as_str()) || !self.prefix.is_empty() {
                self.open_bucket(name);
            }
        }
        if let Some(name) = delete {
            self.confirm = Some(Confirm {
                title: format!("Apagar o bucket \"{name}\"?"),
                text: "O bucket precisa estar vazio. Esta ação não pode ser desfeita.".into(),
                button: "Apagar".into(),
                action: ConfirmAction::DeleteBucket(name),
            });
        }
    }

    // -- list view ----------------------------------------------------------

    fn empty_state(ui: &mut Ui, glyph: &str, title: &str, text: &str) {
        let p = theme::palette(ui.ctx());
        ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
            ui.add_space((ui.available_height() * 0.32).max(20.0));
            theme::big_icon(ui, glyph, 46.0, p.tertiary);
            ui.add_space(6.0);
            ui.label(RichText::new(title).font(theme::semibold(15.0)).color(p.secondary));
            if !text.is_empty() {
                ui.label(RichText::new(text).color(p.tertiary));
            }
        });
    }

    /// Shown while no account is connected but some are saved.
    fn disconnected_state(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let last = self.last_account_index();
        let (mut reconnect, mut manage) = (false, false);
        ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
            ui.add_space((ui.available_height() * 0.30).max(20.0));
            theme::big_icon(ui, icon::CLOUD_SLASH, 52.0, p.tertiary);
            ui.add_space(6.0);
            ui.label(RichText::new("Nenhuma conta conectada").font(theme::semibold(17.0)).color(p.text));
            ui.label(RichText::new("Escolha uma conta na barra lateral para ver os buckets.").color(p.secondary));
            ui.add_space(12.0);
            if let Some(i) = last {
                reconnect = theme::primary_button(ui, &format!("Reconectar a \"{}\"", self.accounts[i].name), true).clicked();
                ui.add_space(4.0);
            }
            manage = theme::secondary_button(ui, "Gerenciar contas…").clicked();
        });
        if reconnect {
            self.reconnect();
        }
        if manage {
            self.open_accounts_sheet();
        }
    }

    fn file_list(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        if self.session.is_none() && !self.accounts.is_empty() {
            self.disconnected_state(ui);
            return;
        }
        if self.session.is_none() {
            let mut add = false;
            ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
                ui.add_space((ui.available_height() * 0.30).max(20.0));
                theme::big_icon(ui, icon::CLOUD, 52.0, p.tertiary);
                ui.add_space(6.0);
                ui.label(RichText::new("Bem-vindo ao Any Browser").font(theme::semibold(17.0)).color(p.text));
                ui.label(RichText::new("Conecte uma conta do Amazon S3 ou de um serviço compatível.").color(p.secondary));
                ui.add_space(12.0);
                add = theme::primary_button(ui, "Adicionar conta…", true).clicked();
            });
            if add {
                self.open_accounts_sheet();
            }
            return;
        }
        if self.bucket.is_none() {
            Self::empty_state(ui, icon::HARD_DRIVES, "Nenhum bucket selecionado", "Escolha um bucket na barra lateral.");
            return;
        }
        self.rebuild_view();
        if !self.filter.is_empty() && !self.in_trash() {
            self.search_scope_bar(ui);
        }
        if self.in_trash() {
            self.trash_bar(ui);
        }
        self.partial_bar(ui);

        if self.view.is_empty() && !self.listing && self.next_page.is_some() && self.loads_by_scrolling() {
            self.load_more(1); // a page may have nothing to show
        }
        if self.view.is_empty() && !self.listing {
            if !self.filter.is_empty() {
                Self::empty_state(ui, icon::MAGNIFYING_GLASS, &format!("Nenhum resultado para \"{}\"", self.filter), "");
            } else if self.in_trash() {
                Self::empty_state(ui, icon::TRASH, "A Lixeira está vazia", "Itens apagados ficam aqui até você esvaziar a Lixeira.");
            } else {
                Self::empty_state(ui, icon::FOLDER_OPEN, "Pasta vazia", if self.read_only() { "" } else { "Arraste arquivos para cá ou clique em Enviar." });
            }
            // Right-click on empty space still offers the folder actions.
            let resp = ui.interact(ui.max_rect(), ui.scope_id().with("empty_bg"), Sense::click());
            resp.context_menu(|ui| {
                ui.set_min_width(200.0);
                self.actions_menu(ui, &[]);
            });
            return;
        }
        match self.view_mode {
            ViewMode::Icons => return self.icon_grid(ui),
            ViewMode::Gallery => return self.gallery_view(ui),
            ViewMode::List => {}
        }

        let mut actions: Vec<ItemAction> = Vec::new();
        let mut sort_by = None;
        let row_height = 24.0;
        let n = self.view.len();
        let sort = self.sort;
        let table_x = ui.available_rect_before_wrap().x_range();
        let list_focused_color = p.selection;
        let mut rename_done: Option<bool> = None;
        let mut last_visible = 0;
        let deep = self.deep_search();
        let in_trash = self.in_trash();
        let bucket_name = self.bucket.clone().unwrap_or_default();
        let dragging = egui::DragAndDrop::payload::<DragItems>(ui.ctx());

        let header = |ui: &mut Ui, label: &str, col: SortColumn, right: bool| -> bool {
            let active = sort.0 == col;
            let text = RichText::new(label)
                .size(11.5)
                .color(if active { p.text } else { p.secondary });
            let text = if active { text.font(theme::semibold(11.5)) } else { text };
            let layout = if right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
            ui.with_layout(layout, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if right {
                    ui.add_space(8.0);
                }
                let mut clicked = false;
                if active && right {
                    let arrow = if sort.1 { icon::CARET_UP } else { icon::CARET_DOWN };
                    clicked |= ui.add(egui::Label::new(RichText::new(arrow).font(theme::ic(10.0)).color(p.secondary)).sense(Sense::click())).clicked();
                }
                clicked |= ui.add(egui::Label::new(text).sense(Sense::click())).clicked();
                if active && !right {
                    let arrow = if sort.1 { icon::CARET_UP } else { icon::CARET_DOWN };
                    clicked |= ui.add(egui::Label::new(RichText::new(arrow).font(theme::ic(10.0)).color(p.secondary)).sense(Sense::click())).clicked();
                }
                clicked
            })
            .inner
        };

        ui.visuals_mut().widgets.noninteractive.bg_stroke = Stroke::NONE;
        let mut table = TableBuilder::new(ui)
            .striped(false)
            .resizable(true)
            .sense(Sense::click_and_drag())
            // No vertical cell margin: rows touch, so stripes and selections form solid bands.
            .cell_margin(Margin::symmetric(4, 0))
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(180.0).clip(true))
            .column(Column::initial(168.0).at_least(90.0).clip(true))
            .column(Column::initial(90.0).at_least(60.0))
            .column(Column::initial(150.0).at_least(70.0).clip(true))
            .animate_scrolling(false);
        if let Some(row) = self.scroll_to.take() {
            table = table.scroll_to_row(row, None);
        }
        table
            .header(24.0, |mut h| {
                h.col(|ui| {
                    ui.add_space(30.0);
                    if header(ui, "Nome", SortColumn::Name, false) {
                        sort_by = Some(SortColumn::Name);
                    }
                });
                h.col(|ui| {
                    if header(ui, if in_trash { "Data em que foi apagado" } else { "Data de modificação" }, SortColumn::Modified, false) {
                        sort_by = Some(SortColumn::Modified);
                    }
                });
                h.col(|ui| {
                    if header(ui, "Tamanho", SortColumn::Size, true) {
                        sort_by = Some(SortColumn::Size);
                    }
                });
                h.col(|ui| {
                    if header(ui, if deep { "Local" } else { "Tipo" }, SortColumn::Kind, false) {
                        sort_by = Some(SortColumn::Kind);
                    }
                });
            })
            .body(|mut body| {
                let top = body.max_rect().top();
                body.ui_mut().painter().hline(table_x, top, Stroke::new(1.0, p.separator));
                body.rows(row_height, n, |mut row| {
                    let vi = row.index();
                    last_visible = last_visible.max(vi);
                    let e = &self.entries[self.view[vi]];
                    let selected = self.selected.contains(&e.key);
                    let cut = self.clip.as_ref().is_some_and(|c| c.cut && c.keys.contains(&e.key));
                    let renaming = self.rename.as_ref().is_some_and(|r| r.key == e.key);
                    row.set_hovered(false);
                    let text_color = if selected { Color32::WHITE } else { p.text };
                    let secondary = if selected { Color32::from_white_alpha(210) } else { p.secondary };
                    row.col(|ui| {
                        // Row background: zebra stripes and the rounded selection.
                        let clip = ui.clip_rect();
                        let cell = ui.max_rect();
                        let full = Rect::from_x_y_ranges(table_x, cell.y_range());
                        let painter = ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(Rect::from_x_y_ranges(table_x, clip.y_range()));
                        if selected {
                            // Adjacent selected rows join into one block, like Finder.
                            let sel_at = |j: usize| self.view.get(j).is_some_and(|&k| self.selected.contains(&self.entries[k].key));
                            let above = vi > 0 && sel_at(vi - 1);
                            let below = sel_at(vi + 1);
                            let r = |join: bool| if join { 0 } else { 5 };
                            let corners = CornerRadius { nw: r(above), ne: r(above), sw: r(below), se: r(below) };
                            let mut rect = full.shrink2(vec2(6.0, 0.0));
                            if !above {
                                rect.min.y += 0.5;
                            }
                            if !below {
                                rect.max.y -= 0.5;
                            }
                            painter.rect_filled(rect, corners, list_focused_color);
                        } else if vi % 2 == 1 {
                            painter.rect_filled(full, CornerRadius::ZERO, p.row_alt);
                        }
                        let drop_here = e.is_dir
                            && dragging.as_ref().is_some_and(|d| !d.keys.contains(&e.key))
                            && ui.ctx().pointer_hover_pos().is_some_and(|pos| full.contains(pos));
                        if drop_here {
                            painter.rect(full.shrink2(vec2(6.0, 1.0)), CornerRadius::same(5), p.accent.gamma_multiply(0.18), Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
                        }
                        ui.add_space(10.0);
                        let (glyph, color, font) = if e.is_dir {
                            (egui_phosphor::fill::FOLDER, if selected { Color32::WHITE } else { p.folder }, theme::icon_fill(16.0))
                        } else {
                            let (g, c) = theme::file_glyph(&e.name);
                            (g, if selected { Color32::WHITE } else { c.unwrap_or(p.secondary) }, theme::ic(16.0))
                        };
                        let mut icon_text = RichText::new(glyph).font(font).color(color);
                        if cut {
                            icon_text = icon_text.color(color.gamma_multiply(0.45));
                        }
                        ui.label(icon_text);
                        ui.add_space(2.0);
                        if renaming {
                            let w = ui.available_width() - 8.0;
                            if let Some(done) = rename_editor(ui, self.rename.as_mut().unwrap(), w) {
                                rename_done = Some(done);
                            }
                        } else {
                            let mut t = RichText::new(&e.name).color(text_color);
                            if cut {
                                t = t.color(text_color.gamma_multiply(0.5));
                            }
                            ui.add(egui::Label::new(t).truncate().selectable(false));
                        }
                    });
                    row.col(|ui| {
                        if let Some(m) = e.modified {
                            ui.label(RichText::new(fmt_date(m)).color(secondary));
                        } else {
                            ui.label(RichText::new("--").color(secondary));
                        }
                    });
                    row.col(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(8.0);
                            let s = if e.is_dir || in_trash { "--".to_string() } else { fmt_size(e.size) };
                            ui.label(RichText::new(s).color(secondary));
                        });
                    });
                    row.col(|ui| {
                        ui.add_space(8.0);
                        if deep {
                            let parent = parent_of(&e.key);
                            let place = if parent.is_empty() { bucket_name.clone() } else { parent.trim_end_matches('/').to_string() };
                            ui.add(egui::Label::new(RichText::new(place).color(secondary)).truncate());
                        } else {
                            ui.label(RichText::new(theme::kind_label(&e.name, e.is_dir)).color(secondary));
                        }
                    });
                    let resp = row.response();
                    item_response(&resp, vi, selected, self.selected.len(), renaming, &mut actions);
                    if e.is_dir {
                        if let Some(items) = resp.dnd_release_payload::<DragItems>() {
                            if !items.keys.contains(&e.key) {
                                actions.push(ItemAction::DropOn(vi, items));
                            }
                        }
                    }
                    resp.context_menu(|ui| {
                        ui.set_min_width(230.0);
                        let sel = self.selected_entries();
                        let sel = if sel.is_empty() { vec![self.entries[self.view[vi]].clone()] } else { sel };
                        self.actions_menu(ui, &sel);
                    });
                });
            });

        if let Some(col) = sort_by {
            if self.sort.0 == col {
                self.sort.1 = !self.sort.1;
            } else {
                self.sort = (col, !matches!(col, SortColumn::Modified | SortColumn::Size));
            }
            self.view_dirty = true;
        }
        self.run_item_actions(ui, actions, rename_done);
        self.scrolled_to(last_visible);

        // Click on empty space below the rows clears the selection.
        let rest = ui.available_rect_before_wrap();
        if rest.height() > 2.0 {
            let resp = ui.interact(rest, ui.scope_id().with("list_bg"), Sense::click());
            if resp.clicked() {
                self.selected.clear();
                self.cursor = None;
                if self.rename.is_some() {
                    self.commit_rename();
                }
            }
            resp.context_menu(|ui| {
                ui.set_min_width(200.0);
                self.actions_menu(ui, &[]);
            });
        }
    }

    /// Says when the list does not have everything, and offers to load it.
    fn partial_bar(&mut self, ui: &mut Ui) {
        let searching = !self.searched.is_empty();
        if !self.stale && (self.next_page.is_none() || (searching && self.listing)) {
            return;
        }
        let p = theme::palette(ui.ctx());
        let n = group_digits(self.entries.len() as u64);
        let (text, button) = if self.next_page.is_none() {
            ("A lista pode estar desatualizada.".to_string(), None)
        } else if searching {
            ("A busca parou antes do fim do bucket para limitar o custo.".to_string(), Some("Continuar busca"))
        } else if !self.filter.is_empty() {
            (format!("Filtrando só os {n} itens carregados."), Some("Carregar tudo"))
        } else if self.sort != (SortColumn::Name, true) {
            (format!("Ordenando só os {n} itens carregados."), Some("Carregar tudo"))
        } else {
            (format!("{n} itens carregados. Role para ver mais."), Some("Carregar tudo"))
        };
        let (mut more, mut refresh) = (false, false);
        ui.horizontal(|ui| {
            ui.set_height(30.0);
            ui.add_space(14.0);
            ui.label(RichText::new(text).color(p.secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                if let Some(b) = button {
                    more = ui
                        .add_enabled(!self.listing, egui::Button::new(b).small())
                        .on_hover_text("Cada 1.000 itens são uma requisição cobrada pelo serviço.")
                        .clicked();
                }
                if self.stale {
                    refresh = ui.add_enabled(!self.listing, egui::Button::new("Atualizar").small()).clicked();
                }
            });
        });
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.separator));
        if refresh {
            self.refresh_keep_selection();
        } else if more {
            self.load_more(if searching { SEARCH_PAGES } else { usize::MAX });
        }
    }

    /// The bar at the top of the trash, like Finder's.
    fn trash_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let mut empty = false;
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.add_space(14.0);
            ui.label(RichText::new("Lixeira").font(theme::semibold(13.0)).color(p.text));
            ui.label(RichText::new("Itens apagados deste bucket ficam aqui até você esvaziar a Lixeira.").color(p.secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                empty = ui.add_enabled(!self.entries.is_empty() && !self.read_only(), egui::Button::new("Esvaziar")).clicked();
            });
        });
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.separator));
        if empty {
            self.ask_empty_trash();
        }
    }

    /// What clicks on items asked for, in any of the views.
    fn run_item_actions(&mut self, ui: &mut Ui, actions: Vec<ItemAction>, rename_done: Option<bool>) {
        if let Some(commit) = rename_done {
            if commit {
                self.commit_rename();
            } else {
                self.rename = None;
            }
        }
        let mut pending_rename: Option<(usize, Instant)> = None;
        for action in actions {
            match action {
                ItemAction::Open(vi) => {
                    self.rename = None;
                    let e = self.entries[self.view[vi]].clone();
                    // ⌘ + double-click opens a folder in a new tab, as in Finder.
                    if e.is_dir && ui.ctx().input(|i| i.modifiers.command) && !trash::is_trash_key(&e.key) {
                        if let Some(b) = self.bucket.clone() {
                            self.new_tab(Some((b, e.key)));
                        }
                    } else {
                        self.open_entry(e);
                    }
                }
                ItemAction::Drag(vi) => {
                    let key = self.entries[self.view[vi]].key.clone();
                    if !self.selected.contains(&key) {
                        self.select_only(vi);
                    }
                    if let Some(bucket) = self.bucket.clone() {
                        if !self.in_trash() && !self.read_only() {
                            let keys = self.selected_entries().into_iter().map(|e| e.key).collect();
                            egui::DragAndDrop::set_payload(ui.ctx(), DragItems { bucket, keys });
                        }
                    }
                }
                ItemAction::DropOn(vi, items) => {
                    let key = self.entries[self.view[vi]].key.clone();
                    if let Some(b) = self.bucket.clone() {
                        self.drop_items(&items, b, key);
                    }
                }
                ItemAction::Click(vi, mods) => {
                    if self.rename.is_some() {
                        self.commit_rename();
                    }
                    self.click_row(vi, mods);
                }
                ItemAction::Menu(vi) => {
                    let key = self.entries[self.view[vi]].key.clone();
                    if !self.selected.contains(&key) {
                        self.select_only(vi);
                    }
                }
                ItemAction::Rename(vi) => {
                    // Wait past the double-click window so a double-click opens instead.
                    pending_rename = Some((vi, Instant::now()));
                }
            }
        }
        if let Some((vi, _)) = pending_rename {
            let id = egui::Id::unique("pending_rename");
            ui.ctx().data_mut(|d| d.insert_temp(id, (vi, ui.ctx().input(|i| i.time))));
        }
        let id = egui::Id::unique("pending_rename");
        if let Some((vi, t)) = ui.ctx().data(|d| d.get_temp::<(usize, f64)>(id)) {
            let now = ui.ctx().input(|i| i.time);
            let dbl = ui.ctx().input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
            if dbl {
                ui.ctx().data_mut(|d| d.remove::<(usize, f64)>(id));
            } else if now - t > 0.5 {
                ui.ctx().data_mut(|d| d.remove::<(usize, f64)>(id));
                if self.cursor == Some(vi) && self.selected.len() == 1 && self.rename.is_none() {
                    self.start_rename();
                }
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(80));
            }
        }
    }

    /// The bar under the toolbar while searching: where to search.
    fn search_scope_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let bucket = self.bucket.clone().unwrap_or_default();
        let at_root = self.prefix.is_empty();
        let mut scope = self.search_scope;
        if at_root && scope == SearchScope::Subfolders {
            scope = SearchScope::Bucket;
        }
        let bucket_label = format!("Todo o \"{bucket}\"");
        let mut options = vec![(SearchScope::Folder, "Esta pasta")];
        if !at_root {
            options.push((SearchScope::Subfolders, "Esta pasta e subpastas"));
        }
        options.push((SearchScope::Bucket, bucket_label.as_str()));
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.add_space(12.0);
            ui.label(RichText::new("Buscar em:").color(p.secondary));
            ui.add_space(4.0);
            if theme::segmented(ui, &mut scope, &options) {
                self.set_search_scope(scope);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                if self.deep_search() {
                    if self.listing || self.search_due.is_some() {
                        ui.label(RichText::new("Buscando…").color(p.secondary));
                        ui.add(egui::Spinner::new().size(12.0).color(p.tertiary));
                    } else {
                        let n = self.view.len();
                        let text = if n == 1 { "1 resultado".to_string() } else { format!("{} resultados", group_digits(n as u64)) };
                        ui.label(RichText::new(text).color(p.secondary));
                    }
                }
            });
        });
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.separator));
    }

    // -- icon view ----------------------------------------------------------

    fn icon_grid(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let pad = 14.0;
        let cell_h = 118.0;
        let avail = ui.available_rect_before_wrap();
        let cols = (((avail.width() - pad * 2.0) / 104.0).floor() as usize).max(1);
        let cell_w = (avail.width() - pad * 2.0) / cols as f32;
        self.grid_cols = cols;
        let n = self.view.len();
        let rows = n.div_ceil(cols);

        // Empty space: clears the selection, offers the folder's actions.
        let bg = ui.interact(avail, ui.scope_id().with("grid_bg"), Sense::click());
        if bg.clicked() {
            self.selected.clear();
            self.cursor = None;
            if self.rename.is_some() {
                self.commit_rename();
            }
        }
        bg.context_menu(|ui| {
            ui.set_min_width(200.0);
            self.actions_menu(ui, &[]);
        });

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(vi) = self.scroll_to.take() {
            // Keep the cursor's row in view.
            let (offset, height) = self.grid_scroll;
            let top = (vi / cols) as f32 * cell_h;
            if top < offset {
                area = area.vertical_scroll_offset(top);
            } else if top + cell_h > offset + height && height > 0.0 {
                area = area.vertical_scroll_offset(top + cell_h - height + pad);
            }
        }
        let mut actions = Vec::new();
        let mut rename_done = None;
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut last_visible = 0;
        let out = area.show_rows(ui, cell_h, rows, |ui, range| {
            last_visible = range.end * cols;
            for r in range {
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    for c in 0..cols {
                        let vi = r * cols + c;
                        if vi >= n {
                            break;
                        }
                        let (rect, resp) = ui.allocate_exact_size(vec2(cell_w, cell_h), Sense::click_and_drag());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        self.icon_cell(ui, rect, vi, &p, &mut rename_done);
                        let e = &self.entries[self.view[vi]];
                        let selected = self.selected.contains(&e.key);
                        let renaming = self.rename.as_ref().is_some_and(|r| r.key == e.key);
                        item_response(&resp, vi, selected, self.selected.len(), renaming, &mut actions);
                    if e.is_dir {
                        if let Some(items) = resp.dnd_release_payload::<DragItems>() {
                            if !items.keys.contains(&e.key) {
                                actions.push(ItemAction::DropOn(vi, items));
                            }
                        }
                    }
                        resp.context_menu(|ui| {
                            ui.set_min_width(230.0);
                            let sel = self.selected_entries();
                            let sel = if sel.is_empty() { vec![self.entries[self.view[vi]].clone()] } else { sel };
                            self.actions_menu(ui, &sel);
                        });
                    }
                });
            }
        });
        self.grid_scroll = (out.state.clamped_offset().y, out.inner_rect.height());
        self.run_item_actions(ui, actions, rename_done);
        self.scrolled_to(last_visible);
    }

    /// One item of the icon view: a big icon or thumbnail with the name under it.
    fn icon_cell(&mut self, ui: &mut Ui, rect: Rect, vi: usize, p: &Palette, rename_done: &mut Option<bool>) {
        let e = self.entries[self.view[vi]].clone();
        let selected = self.selected.contains(&e.key);
        let cut = self.clip.as_ref().is_some_and(|c| c.cut && c.keys.contains(&e.key));
        let painter = ui.painter().clone();
        let icon_rect = Rect::from_center_size(pos2(rect.center().x, rect.top() + 44.0), vec2(64.0, 64.0));
        if selected {
            painter.rect_filled(icon_rect.expand(6.0), CornerRadius::same(7), p.sidebar_selection);
        }
        let dragging = egui::DragAndDrop::payload::<DragItems>(ui.ctx());
        if e.is_dir
            && dragging.is_some_and(|d| !d.keys.contains(&e.key))
            && ui.ctx().pointer_hover_pos().is_some_and(|pos| rect.contains(pos))
        {
            painter.rect(icon_rect.expand(6.0), CornerRadius::same(7), p.accent.gamma_multiply(0.18), Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
        }
        let dim = |c: Color32| if cut { c.gamma_multiply(0.45) } else { c };
        if e.is_dir {
            painter.text(icon_rect.center(), Align2::CENTER_CENTER, egui_phosphor::fill::FOLDER, theme::icon_fill(64.0), dim(p.folder));
        } else if let Some(tex) = self.thumbnail(&e) {
            let size = tex.resolution_vec2();
            let scale = (64.0 / size.x).min(64.0 / size.y);
            let r = Rect::from_center_size(icon_rect.center(), size * scale);
            painter.rect_filled(r.expand(1.0), CornerRadius::same(2), p.separator);
            painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), dim(Color32::WHITE));
        } else {
            let (g, c) = theme::file_glyph(&e.name);
            painter.text(icon_rect.center(), Align2::CENTER_CENTER, g, theme::ic(54.0), dim(c.unwrap_or(p.secondary)));
        }

        let label_top = icon_rect.bottom() + 10.0;
        let width = rect.width() - 10.0;
        if self.rename.as_ref().is_some_and(|r| r.key == e.key) {
            let edit_rect = Rect::from_min_size(pos2(rect.center().x - width / 2.0, label_top - 2.0), vec2(width, 22.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(edit_rect), |ui| {
                if let Some(done) = rename_editor(ui, self.rename.as_mut().unwrap(), width) {
                    *rename_done = Some(done);
                }
            });
            return;
        }
        let color = if selected { Color32::WHITE } else { dim(p.text) };
        let mut job = egui::text::LayoutJob::simple(e.name.clone(), FontId::proportional(12.0), color, width);
        job.wrap.max_rows = 2;
        job.halign = Align::Center;
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let pos = pos2(rect.center().x, label_top);
        if selected {
            let r = galley.rect.translate(pos.to_vec2()).expand2(vec2(5.0, 1.5));
            painter.rect_filled(r, CornerRadius::same(4), p.selection);
        }
        painter.galley(pos, galley, color);
    }

    // -- gallery view -------------------------------------------------------

    fn gallery_view(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        if self.cursor.is_none() && !self.view.is_empty() {
            let first = self.selected_entries().first().and_then(|e| self.view.iter().position(|&i| self.entries[i].key == e.key));
            self.select_only(first.unwrap_or(0));
        }
        if let Some(c) = self.cursor {
            self.scrolled_to(c);
        }
        let Some(e) = self.cursor.and_then(|c| self.view.get(c)).map(|&i| self.entries[i].clone()) else {
            return;
        };
        let full = ui.available_rect_before_wrap();
        let strip_h = 96.0;
        let caption_h = 52.0;
        let preview_rect = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - strip_h - caption_h)).shrink2(vec2(28.0, 20.0));
        let caption_rect = Rect::from_min_max(pos2(full.min.x, preview_rect.max.y + 20.0), pos2(full.max.x, full.max.y - strip_h));
        let strip_rect = Rect::from_min_max(pos2(full.min.x, full.max.y - strip_h), full.max);

        // Load the big preview once the cursor settles.
        let wants_preview = !e.is_dir && !matches!(preview_kind(&e.name), PreviewKind::Unknown) || (!e.is_dir && e.size <= PREVIEW_TEXT_MAX);
        if wants_preview && self.gallery.as_ref().is_none_or(|g| g.key != e.key) {
            let due = match &self.gallery_pending {
                Some((k, at)) if *k == e.key => *at,
                _ => {
                    let at = Instant::now() + Duration::from_millis(140);
                    self.gallery_pending = Some((e.key.clone(), at));
                    at
                }
            };
            if Instant::now() >= due {
                self.gallery_pending = None;
                if let Some(q) = self.load_preview(&e) {
                    if let Some(old) = self.gallery.replace(q) {
                        self.forget_preview(&old);
                    }
                }
            } else {
                ui.ctx().request_repaint_after(due - Instant::now());
            }
        }

        let painter = ui.painter().clone();
        let big_icon = |ui: &mut Ui| {
            let (g, c, f) = if e.is_dir {
                (egui_phosphor::fill::FOLDER, p.folder, theme::icon_fill(150.0))
            } else {
                let (g, c) = theme::file_glyph(&e.name);
                (g, c.unwrap_or(p.secondary), theme::ic(140.0))
            };
            ui.painter().text(preview_rect.center(), Align2::CENTER_CENTER, g, f, c);
        };
        let content = self.gallery.as_ref().filter(|g| g.key == e.key).map(|g| g.content.clone());
        match content {
            Some(PreviewContent::Image(uri)) => {
                ui.put(
                    preview_rect,
                    egui::Image::new(uri)
                        .fit_to_exact_size(preview_rect.size())
                        .maintain_aspect_ratio(true)
                        .texture_options(egui::TextureOptions::LINEAR)
                        .corner_radius(4),
                );
            }
            Some(PreviewContent::Text(text, _)) => {
                let page = Rect::from_center_size(preview_rect.center(), vec2(preview_rect.width().min(620.0), preview_rect.height()));
                painter.rect(page, CornerRadius::same(6), p.field, Stroke::new(1.0, p.separator), egui::StrokeKind::Inside);
                ui.scope_builder(egui::UiBuilder::new().max_rect(page.shrink(16.0)), |ui| {
                    egui::ScrollArea::vertical().id_salt("gallery_text").auto_shrink([false, false]).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(text).monospace().size(11.5).color(p.text)).wrap());
                    });
                });
            }
            _ => {
                // While the full image loads, show its thumbnail.
                if let Some(tex) = self.thumbnail(&e) {
                    let size = tex.resolution_vec2();
                    let scale = (preview_rect.width() / size.x).min(preview_rect.height() / size.y);
                    let r = Rect::from_center_size(preview_rect.center(), size * scale);
                    painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                } else {
                    big_icon(ui);
                }
            }
        }

        // Caption: name (renamed in place) and kind and size.
        let mut rename_done = None;
        if self.rename.as_ref().is_some_and(|r| r.key == e.key) {
            let r = Rect::from_center_size(pos2(caption_rect.center().x, caption_rect.top() + 10.0), vec2(320.0, 22.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                if let Some(done) = rename_editor(ui, self.rename.as_mut().unwrap(), 320.0) {
                    rename_done = Some(done);
                }
            });
        } else {
            painter.text(pos2(caption_rect.center().x, caption_rect.top() + 10.0), Align2::CENTER_CENTER, &e.name, theme::semibold(14.0), p.text);
        }
        let detail = if e.is_dir {
            "Pasta".to_string()
        } else {
            format!("{} — {}", theme::kind_label(&e.name, false), fmt_size(e.size))
        };
        painter.text(pos2(caption_rect.center().x, caption_rect.top() + 30.0), Align2::CENTER_CENTER, detail, FontId::proportional(12.0), p.secondary);

        // Strip of all items.
        painter.hline(strip_rect.x_range(), strip_rect.top(), Stroke::new(1.0, p.separator));
        let mut actions = Vec::new();
        let scroll_to = self.scroll_to.take();
        ui.scope_builder(egui::UiBuilder::new().max_rect(strip_rect.shrink2(vec2(12.0, 0.0))), |ui| {
            egui::ScrollArea::horizontal().id_salt("gallery_strip").auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for vi in 0..self.view.len() {
                        let it = self.entries[self.view[vi]].clone();
                        let selected = self.selected.contains(&it.key);
                        let (rect, resp) = ui.allocate_exact_size(vec2(68.0, 68.0), Sense::click());
                        if scroll_to == Some(vi) {
                            ui.scroll_to_rect(rect, Some(Align::Center));
                        }
                        if ui.is_rect_visible(rect) {
                            let inner = rect.shrink(4.0);
                            if it.is_dir {
                                ui.painter().text(inner.center(), Align2::CENTER_CENTER, egui_phosphor::fill::FOLDER, theme::icon_fill(48.0), p.folder);
                            } else if let Some(tex) = self.thumbnail(&it) {
                                let size = tex.resolution_vec2();
                                let scale = (inner.width() / size.x).min(inner.height() / size.y);
                                let r = Rect::from_center_size(inner.center(), size * scale);
                                ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            } else {
                                let (g, c) = theme::file_glyph(&it.name);
                                ui.painter().text(inner.center(), Align2::CENTER_CENTER, g, theme::ic(40.0), c.unwrap_or(p.secondary));
                            }
                            if selected {
                                ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(3.0, p.accent), egui::StrokeKind::Inside);
                            }
                        }
                        let resp = resp.on_hover_text(&it.name);
                        item_response(&resp, vi, selected, self.selected.len(), true, &mut actions);
                        resp.context_menu(|ui| {
                            ui.set_min_width(230.0);
                            let sel = self.selected_entries();
                            let sel = if sel.is_empty() { vec![it.clone()] } else { sel };
                            self.actions_menu(ui, &sel);
                        });
                    }
                });
            });
        });
        ui.allocate_rect(full, Sense::hover());
        self.run_item_actions(ui, actions, rename_done);
    }

    fn click_row(&mut self, vi: usize, mods: egui::Modifiers) {
        let key = self.entries[self.view[vi]].key.clone();
        if mods.shift {
            let from = self.anchor.unwrap_or(vi);
            let (a, b) = if from <= vi { (from, vi) } else { (vi, from) };
            if !mods.command {
                self.selected.clear();
            }
            for i in a..=b {
                self.selected.insert(self.entries[self.view[i]].key.clone());
            }
            self.cursor = Some(vi);
        } else if mods.command {
            if !self.selected.remove(&key) {
                self.selected.insert(key);
            }
            self.cursor = Some(vi);
            self.anchor = Some(vi);
        } else {
            self.selected.clear();
            self.selected.insert(key);
            self.cursor = Some(vi);
            self.anchor = Some(vi);
        }
    }

    // -- path bar -----------------------------------------------------------

    fn path_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let mut go = None;
        let mut dropped: Option<(Arc<DragItems>, String)> = None;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(8.0);
            if let Some(bucket) = self.bucket.clone() {
                // In search results the bar shows where the selected item lives.
                let shown = match self.selected_entries().as_slice() {
                    [one] if self.deep_search() => parent_of(&one.key),
                    _ => self.prefix.clone(),
                };
                let crumb = |ui: &mut Ui, glyph: &str, glyph_font: FontId, color: Color32, label: &str| {
                    ui.add(
                        egui::Button::new((
                            RichText::new(glyph).font(glyph_font).color(color),
                            RichText::new(label).size(11.5).color(p.secondary),
                        ))
                        .frame(false),
                    )
                };
                let r = crumb(ui, icon::HARD_DRIVES, theme::ic(12.0), p.accent, &bucket);
                if r.clicked() {
                    go = Some(String::new());
                }
                if let Some(items) = self.drop_target(ui, &r, r.rect) {
                    dropped = Some((items, String::new()));
                }
                let mut acc = String::new();
                for seg in shown.split('/').filter(|s| !s.is_empty()) {
                    acc.push_str(seg);
                    acc.push('/');
                    ui.label(RichText::new(icon::CARET_RIGHT).font(theme::ic(10.0)).color(p.tertiary));
                    let r = if acc == trash::PREFIX {
                        crumb(ui, icon::TRASH, theme::ic(12.0), p.secondary, "Lixeira")
                    } else {
                        crumb(ui, egui_phosphor::fill::FOLDER, theme::icon_fill(12.0), p.folder, seg)
                    };
                    if r.clicked() {
                        go = Some(acc.clone());
                    }
                    if let Some(items) = self.drop_target(ui, &r, r.rect) {
                        dropped = Some((items, acc.clone()));
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                if self.bucket.is_some() {
                    let n = self.view.len();
                    let total: u64 = self.view.iter().map(|&i| self.entries[i].size).sum();
                    let more = if self.next_page.is_some() { "+" } else { "" };
                    let items = if n == 1 && more.is_empty() { "1 item".to_string() } else { format!("{n}{more} itens") };
                    let text = if self.in_trash() {
                        // Sizes are not known in the trash listing.
                        if self.selected.is_empty() { items } else { format!("{} de {items} selecionado(s)", self.selected.len()) }
                    } else if self.selected.is_empty() {
                        format!("{items}, {}", fmt_size(total))
                    } else {
                        let sel = self.selected_entries();
                        let s: u64 = sel.iter().map(|e| e.size).sum();
                        if sel.iter().all(|e| e.is_dir) {
                            format!("{} de {items} selecionado(s)", sel.len())
                        } else {
                            format!("{} de {items} selecionado(s), {}", sel.len(), fmt_size(s))
                        }
                    };
                    ui.label(RichText::new(text).size(11.5).color(p.secondary));
                }
            });
        });
        if let Some(prefix) = go {
            if prefix != self.prefix || !self.filter.is_empty() {
                self.navigate(prefix);
            }
        }
        if let (Some((items, prefix)), Some(bucket)) = (dropped, self.bucket.clone()) {
            self.drop_items(&items, bucket, prefix);
        }
    }

    // -- inspector ----------------------------------------------------------

    fn inspector_panel(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let sel = self.selected_entries();
        ui.add_space(16.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 4.0);
            match sel.len() {
                0 => self.inspector_bucket(ui, &p),
                1 if sel[0].is_dir => {
                    let e = &sel[0];
                    inspector_header(ui, &p, egui_phosphor::fill::FOLDER, Some(p.folder), true, &e.name, "Pasta");
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if theme::secondary_button(ui, "Abrir").clicked() {
                            self.navigate(e.key.clone());
                        }
                        if theme::secondary_button(ui, "Baixar…").clicked() {
                            self.download_selected();
                        }
                    });
                }
                1 => self.inspector_file(ui, &p, &sel[0]),
                n => {
                    let total: u64 = sel.iter().map(|e| e.size).sum();
                    let folders = sel.iter().filter(|e| e.is_dir).count();
                    let sub = if folders > 0 {
                        format!("{} — {folders} pasta(s) não somadas", fmt_size(total))
                    } else {
                        fmt_size(total)
                    };
                    inspector_header(ui, &p, icon::FILES, None, false, &format!("{n} itens"), &sub);
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if theme::secondary_button(ui, "Baixar…").clicked() {
                            self.download_selected();
                        }
                    });
                }
            }
        });
    }

    fn inspector_bucket(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(bucket) = self.bucket.clone() else {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.label(RichText::new("Nada selecionado").color(p.tertiary));
            });
            return;
        };
        inspector_header(ui, p, icon::HARD_DRIVES, Some(p.accent), false, &bucket, "Bucket");
        ui.add_space(14.0);
        let files = self.entries.iter().filter(|e| !e.is_dir).count();
        let folders = self.entries.len() - files;
        let total: u64 = self.entries.iter().map(|e| e.size).sum();
        info_grid(ui, p, "bucket_info", |row| {
            row(if self.next_page.is_some() { "Carregados" } else { "Nesta pasta" }, format!("{files} arquivo(s), {folders} pasta(s)"));
            row("Tamanho", fmt_size(total));
            if let Some(a) = self.account.and_then(|i| self.accounts.get(i)) {
                match a.kind {
                    AccountKind::Aws => row("Serviço", "Amazon S3".into()),
                    AccountKind::Compatible => row("Endpoint", a.endpoint.clone()),
                }
            }
        });
        ui.add_space(14.0);
        theme::separator(ui);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Versionamento").color(p.text));
                let text = match self.versioning.as_deref() {
                    Some("Enabled") => "Mantém versões anteriores dos arquivos.",
                    Some("Suspended") => "Suspenso: novas versões não são guardadas.",
                    Some(_) => "Desativado.",
                    None => "Verificando…",
                };
                ui.label(RichText::new(text).small().color(p.secondary));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut on = self.versioning.as_deref() == Some("Enabled");
                let ro = self.read_only();
                if self.versioning.is_some() && ui.add_enabled_ui(!ro, |ui| theme::switch(ui, &mut on)).inner.changed() {
                    self.set_versioning(on);
                }
            });
        });
        ui.add_space(14.0);
        if theme::secondary_button(ui, "Sincronizar pasta…").clicked() {
            self.open_sync_sheet();
        }
    }

    fn inspector_file(&mut self, ui: &mut Ui, p: &Palette, e: &Entry) {
        let ro = self.read_only();
        let (g, c) = theme::file_glyph(&e.name);
        inspector_header(ui, p, g, c, false, &e.name, &format!("{} — {}", theme::kind_label(&e.name, false), fmt_size(e.size)));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if theme::secondary_button(ui, "Abrir").clicked() {
                self.open_file(e);
            }
            if theme::secondary_button(ui, "Baixar…").clicked() {
                self.download_selected();
            }
            if ui.add(egui::Button::new(RichText::new(icon::LINK).font(theme::ic(15.0))).min_size(vec2(30.0, 26.0))).on_hover_text("Copiar link…").clicked() {
                self.open_share(e);
            }
        });
        ui.add_space(12.0);
        let mut tab = self.inspector.tab;
        if theme::segmented(
            ui,
            &mut tab,
            &[
                (InfoTab::General, "Geral"),
                (InfoTab::Metadata, "Metadados"),
                (InfoTab::Access, "Acesso"),
                (InfoTab::Versions, "Versões"),
            ],
        ) {
            self.inspector.tab = tab;
        }
        ui.add_space(12.0);
        if let Some(err) = &self.inspector.error {
            ui.label(RichText::new(err).small().color(p.danger));
            ui.add_space(6.0);
        }
        let loading = self.inspector.key.as_deref() != Some(e.key.as_str()) || self.inspector.props.is_none();
        match self.inspector.tab {
            InfoTab::General => {
                let Some(props) = self.inspector.props.clone().filter(|_| !loading) else {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                };
                info_grid(ui, p, "general", |row| {
                    row("Tamanho", format!("{} ({} bytes)", fmt_size(props.size), group_digits(props.size)));
                    row(
                        "Modificado",
                        props.modified.map(|m| fmt_date(m)).unwrap_or_else(|| "--".into()),
                    );
                    if !props.content_type.is_empty() {
                        row("Tipo", props.content_type.clone());
                    }
                    row("Classe", props.storage_class.clone());
                    row("ETag", props.etag.clone());
                    if !props.version_id.is_empty() && props.version_id != "null" {
                        row("Versão", props.version_id.clone());
                    }
                    row("Criptografia", if props.encryption.is_empty() { "Nenhuma".into() } else { props.encryption.clone() });
                    row("Caminho", e.key.clone());
                });
            }
            InfoTab::Metadata => {
                if loading {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                }
                if ro {
                    ui.disable();
                }
                let mut save = false;
                let ed = &mut self.inspector.edit;
                let w = ui.available_width();
                for (label, value, hint) in [
                    ("Content-Type", &mut ed.content_type, "application/octet-stream"),
                    ("Cache-Control", &mut ed.cache_control, "max-age=3600"),
                    ("Content-Disposition", &mut ed.content_disposition, "attachment"),
                    ("Content-Encoding", &mut ed.content_encoding, "gzip"),
                ] {
                    ui.label(RichText::new(label).small().color(p.secondary));
                    theme::text_field(ui, value, hint, w);
                    ui.add_space(4.0);
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Metadados personalizados").font(theme::semibold(12.0)).color(p.text));
                let mut remove = None;
                for (i, (k, v)) in ed.metadata.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        theme::text_field(ui, k, "chave", (w - 40.0) * 0.4);
                        theme::text_field(ui, v, "valor", (w - 40.0) * 0.6);
                        if theme::tool_button(ui, icon::MINUS_CIRCLE, "Remover", true).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    ed.metadata.remove(i);
                }
                if ui.add(egui::Button::new(RichText::new("+ Adicionar").color(p.accent)).frame(false)).clicked() {
                    ed.metadata.push((String::new(), String::new()));
                }
                ui.add_space(10.0);
                let changed = self.inspector.props.as_ref().is_some_and(|o| !same_meta(o, &self.inspector.edit));
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Salvar", changed).clicked() {
                        save = true;
                    }
                    if changed && theme::secondary_button(ui, "Desfazer").clicked() {
                        if let Some(o) = self.inspector.props.clone() {
                            self.inspector.edit = o;
                        }
                    }
                });
                if save && !self.deny_write() {
                    if let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) {
                        let edit = self.inspector.edit.clone();
                        self.inspector.props = Some(edit.clone());
                        let key = e.key.clone();
                        self.job(false, false, async move {
                            session.update_metadata(&bucket, &key, &edit).await?;
                            Ok("Metadados salvos".into())
                        });
                    }
                }
            }
            InfoTab::Access => {
                let Some((owner, grants)) = self.inspector.acl.clone() else {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                };
                let public = grants.iter().any(|g| g.grantee.starts_with("Todos"));
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Acesso público").color(p.text));
                        ui.label(
                            RichText::new(if public { "Qualquer pessoa pode ler este arquivo." } else { "Somente quem tem permissão." })
                                .small()
                                .color(p.secondary),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut on = public;
                        if ui.add_enabled_ui(!ro, |ui| theme::switch(ui, &mut on)).inner.changed() {
                            self.set_public(e.key.clone(), on);
                        }
                    });
                });
                ui.add_space(12.0);
                ui.label(RichText::new(format!("Dono: {owner}")).small().color(p.secondary));
                ui.add_space(6.0);
                for g in &grants {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::USER_CIRCLE).font(theme::ic(16.0)).color(p.secondary));
                        ui.add(egui::Label::new(RichText::new(&g.grantee).color(p.text)).truncate());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(permission_label(&g.permission)).small().color(p.secondary));
                        });
                    });
                }
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Buckets com \"Object Ownership\" definido como \"Bucket owner enforced\" não usam ACLs.")
                        .small()
                        .color(p.tertiary),
                );
            }
            InfoTab::Versions => {
                let Some(versions) = self.inspector.versions.clone() else {
                    ui.add(egui::Spinner::new().color(p.tertiary));
                    return;
                };
                if versions.len() <= 1 && self.versioning.as_deref() != Some("Enabled") {
                    ui.label(RichText::new("O versionamento está desativado neste bucket.").color(p.secondary));
                    ui.add_space(6.0);
                    if !ro && ui.link("Ativar versionamento").clicked() {
                        self.set_versioning(true);
                    }
                    return;
                }
                let mut download = None;
                let mut restore = None;
                let mut delete = None;
                for v in &versions {
                    ui.horizontal(|ui| {
                        let dot = if v.is_latest { p.accent } else { p.tertiary };
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, dot);
                        ui.vertical(|ui| {
                            let when = v.modified.map(fmt_date).unwrap_or_default();
                            let title = if v.is_latest { format!("{when} (atual)") } else { when };
                            ui.label(RichText::new(title).color(p.text));
                            let sub = if v.is_delete_marker { "Marcado como apagado".to_string() } else { fmt_size(v.size) };
                            ui.label(RichText::new(sub).small().color(p.secondary));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let more = theme::tool_button(ui, icon::DOTS_THREE, "", !(ro && v.is_delete_marker));
                            egui::Popup::menu(&more).show(|ui| {
                                ui.set_min_width(180.0);
                                if !v.is_delete_marker && menu_item(ui, "Baixar esta versão…", None) {
                                    download = Some(v.version_id.clone());
                                }
                                if ro {
                                    return;
                                }
                                if !v.is_latest && !v.is_delete_marker && menu_item(ui, "Restaurar como atual", None) {
                                    restore = Some(v.version_id.clone());
                                }
                                ui.separator();
                                if ui.add(egui::Button::new(RichText::new("Apagar versão…").color(p.danger)).frame(false)).clicked() {
                                    delete = Some(v.version_id.clone());
                                    ui.close();
                                }
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
                self.version_actions(e, download, restore, delete);
            }
        }
    }

    fn set_public(&mut self, key: String, public: bool) {
        if self.deny_write() {
            return;
        }
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        self.inspector.acl = None;
        self.inspector.acl_loading = true;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.job(false, false, async move {
            let r = session.set_canned_acl(&bucket, &key, public).await;
            let acl = session.get_acl(&bucket, &key).await;
            let _ = tx.send(Msg::Acl { key, result: acl });
            ctx.request_repaint();
            r?;
            Ok(if public { "Arquivo público".into() } else { "Arquivo privado".into() })
        });
    }

    fn version_actions(&mut self, e: &Entry, download: Option<String>, restore: Option<String>, delete: Option<String>) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let key = e.key.clone();
        if let Some(vid) = download {
            if let Some(path) = rfd::FileDialog::new().set_title("Salvar versão como").set_file_name(&e.name).save_file() {
                let (s, b, k) = (session.clone(), bucket.clone(), key.clone());
                self.job(false, false, async move {
                    download_version_to(&s, &b, &k, &vid, &path).await?;
                    Ok("Versão baixada".into())
                });
            }
        }
        if let Some(vid) = restore {
            self.inspector.versions = None;
            self.inspector.versions_loading = true;
            let tx = self.tx.clone();
            let ctx = self.ctx.clone();
            let (s, b, k) = (session.clone(), bucket.clone(), key.clone());
            self.job(true, false, async move {
                let r = s.restore_version(&b, &k, &vid).await;
                let _ = tx.send(Msg::Versions { result: s.versions(&b, &k).await, key: k });
                ctx.request_repaint();
                r?;
                Ok("Versão restaurada".into())
            });
        }
        if let Some(vid) = delete {
            self.confirm = Some(Confirm {
                title: "Apagar esta versão?".into(),
                text: "A versão será apagada permanentemente. Esta ação não pode ser desfeita.".into(),
                button: "Apagar".into(),
                action: ConfirmAction::DeleteVersion { bucket, key, version: vid },
            });
        }
    }

    // -- keyboard -----------------------------------------------------------

    fn keyboard(&mut self, ctx: &egui::Context) {
        let cmd_comma = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Comma));
        if cmd_comma {
            self.open_accounts_sheet();
        }
        if !self.any_sheet_open() {
            use egui::Modifiers as M;
            let pressed = |m: M, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
            if pressed(M::COMMAND, Key::T) && self.session.is_some() {
                self.new_tab(None);
            }
            if pressed(M::COMMAND, Key::W) {
                self.close_tab(self.active_tab);
            }
            let n = self.tabs.len();
            if n > 1 {
                if pressed(M::CTRL | M::SHIFT, Key::Tab) || pressed(M::COMMAND | M::SHIFT, Key::OpenBracket) {
                    self.switch_tab((self.active_tab + n - 1) % n);
                } else if pressed(M::CTRL, Key::Tab) || pressed(M::COMMAND | M::SHIFT, Key::CloseBracket) {
                    self.switch_tab((self.active_tab + 1) % n);
                }
            }
        }
        if self.any_sheet_open() {
            return;
        }
        if self.quicklook.is_some() {
            self.quicklook_keys(ctx);
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
            self.focus_search = true;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::I)) {
            self.show_inspector = !self.show_inspector;
            self.save_ui_state();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::ALT, Key::S)) {
            self.show_sidebar = !self.show_sidebar;
            self.save_ui_state();
        }
        if ctx.memory(|m| m.focused().is_some()) || self.rename.is_some() {
            return;
        }
        use egui::Modifiers as M;
        let mut events = Vec::new();
        ctx.input(|i| events = i.events.clone());
        let pressed = |m: M, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if pressed(M::COMMAND | M::SHIFT, Key::N) {
            self.new_folder();
        }
        if pressed(M::COMMAND | M::SHIFT, Key::U) {
            self.pick_and_upload_files();
        }
        if pressed(M::COMMAND | M::SHIFT, Key::C) {
            if let Some(e) = self.selected_entries().first() {
                self.ctx.copy_text(e.key.clone());
                self.toast_info("Caminho copiado");
            }
        }
        if pressed(M::COMMAND, Key::OpenBracket) {
            self.go_back();
        }
        if pressed(M::COMMAND, Key::CloseBracket) {
            self.go_forward();
        }
        if pressed(M::COMMAND, Key::ArrowUp) {
            self.go_up();
        }
        if pressed(M::COMMAND, Key::ArrowDown) || pressed(M::COMMAND, Key::O) {
            if let Some(e) = self.selected_entries().first().cloned() {
                self.open_entry(e);
            }
        }
        if pressed(M::COMMAND, Key::R) || pressed(M::NONE, Key::F5) {
            self.refresh_keep_selection();
        }
        if pressed(M::COMMAND, Key::A) {
            self.selected = self.view.iter().map(|&i| self.entries[i].key.clone()).collect();
            if self.next_page.is_some() {
                self.toast_info("Só os itens já carregados foram selecionados. Use \"Carregar tudo\" para incluir o resto.");
            }
        }
        // The more specific shortcuts first: extra modifiers still match the plain ones.
        if pressed(M::COMMAND | M::ALT, Key::Backspace) || pressed(M::SHIFT, Key::Delete) {
            self.ask_delete_selected();
        }
        if pressed(M::COMMAND, Key::Backspace) || pressed(M::NONE, Key::Delete) {
            self.trash_selected();
        }
        if pressed(M::COMMAND, Key::Z) {
            self.undo_last();
        }
        for (k, mode) in [(Key::Num1, ViewMode::List), (Key::Num2, ViewMode::Icons), (Key::Num3, ViewMode::Gallery)] {
            if pressed(M::COMMAND, k) {
                self.set_view_mode(mode);
            }
        }
        if (pressed(M::NONE, Key::Enter) || pressed(M::NONE, Key::F2)) && !self.selected.is_empty() && !self.deny_write() {
            self.start_rename();
        }
        if pressed(M::NONE, Key::Backspace) {
            self.go_up();
        }
        if pressed(M::NONE, Key::Escape) {
            self.selected.clear();
            self.cursor = None;
        }
        if pressed(M::NONE, Key::Space) {
            if let Some(e) = self.selected_entries().first().cloned() {
                if e.is_dir {
                    self.navigate(e.key);
                } else {
                    self.open_quicklook(&e);
                }
            }
        }
        // Arrow keys move the selection; Shift extends it.
        let n = self.view.len();
        if n > 0 {
            let mut target = None;
            let mut extend = false;
            // In the icon view, up and down move a whole row.
            let (vert, horiz) = match self.view_mode {
                ViewMode::List => (1isize, 0isize),
                ViewMode::Icons => (self.grid_cols.max(1) as isize, 1),
                ViewMode::Gallery => (1, 1),
            };
            let mut moves = vec![
                (M::SHIFT, Key::ArrowDown, vert),
                (M::SHIFT, Key::ArrowUp, -vert),
                (M::NONE, Key::ArrowDown, vert),
                (M::NONE, Key::ArrowUp, -vert),
                (M::NONE, Key::PageDown, 15 * vert),
                (M::NONE, Key::PageUp, -15 * vert),
            ];
            if horiz > 0 {
                moves.extend([
                    (M::SHIFT, Key::ArrowRight, horiz),
                    (M::SHIFT, Key::ArrowLeft, -horiz),
                    (M::NONE, Key::ArrowRight, horiz),
                    (M::NONE, Key::ArrowLeft, -horiz),
                ]);
            }
            for (m, k, delta) in moves {
                if pressed(m, k) {
                    let cur = self.cursor.map(|c| c as isize).unwrap_or(if delta > 0 { -1 } else { n as isize });
                    target = Some((cur + delta).clamp(0, n as isize - 1) as usize);
                    extend = m == M::SHIFT;
                }
            }
            if pressed(M::NONE, Key::Home) {
                target = Some(0);
            }
            if pressed(M::NONE, Key::End) {
                target = Some(n - 1);
            }
            if let Some(t) = target {
                if extend {
                    let anchor = self.anchor.unwrap_or(t);
                    let (a, b) = if anchor <= t { (anchor, t) } else { (t, anchor) };
                    self.selected = (a..=b).map(|i| self.entries[self.view[i]].key.clone()).collect();
                    self.cursor = Some(t);
                    self.scroll_to = Some(t);
                } else {
                    self.select_only(t);
                }
            }
        }
        for ev in events {
            match ev {
                Event::Copy => self.copy_selected(false),
                Event::Cut => self.copy_selected(true),
                Event::Paste(_) if self.clip.is_some() => self.paste(),
                Event::Text(t) => {
                    // Type to select, as in Finder.
                    let mods = ctx.input(|i| i.modifiers);
                    if mods.command || mods.ctrl || t.trim().is_empty() {
                        continue;
                    }
                    let now = Instant::now();
                    if now.duration_since(self.typeahead.1) > Duration::from_millis(900) {
                        self.typeahead.0.clear();
                    }
                    self.typeahead.0.push_str(&t.to_lowercase());
                    self.typeahead.1 = now;
                    let q = self.typeahead.0.clone();
                    if let Some(vi) = self
                        .view
                        .iter()
                        .position(|&i| self.entries[i].name.to_lowercase().starts_with(&q))
                    {
                        self.select_only(vi);
                    }
                }
                _ => {}
            }
        }
    }

    fn quicklook_keys(&mut self, ctx: &egui::Context) {
        use egui::Modifiers as M;
        let pressed = |m: M, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(M::NONE, Key::Space) || pressed(M::NONE, Key::Escape) {
            self.quicklook = None;
            return;
        }
        let mut delta = 0isize;
        if pressed(M::NONE, Key::ArrowDown) || pressed(M::NONE, Key::ArrowRight) {
            delta = 1;
        }
        if pressed(M::NONE, Key::ArrowUp) || pressed(M::NONE, Key::ArrowLeft) {
            delta = -1;
        }
        if delta != 0 {
            let cur = self.cursor.unwrap_or(0) as isize;
            // Skip folders while flipping through previews.
            let mut i = cur + delta;
            while i >= 0 && (i as usize) < self.view.len() {
                let e = self.entries[self.view[i as usize]].clone();
                if !e.is_dir {
                    self.select_only(i as usize);
                    self.open_quicklook(&e);
                    break;
                }
                i += delta;
            }
        }
    }

    fn any_sheet_open(&self) -> bool {
        self.accounts_sheet.is_some()
            || self.confirm.is_some()
            || self.input.is_some()
            || self.share.is_some()
            || self.sync.is_some()
    }

    fn dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.upload_paths(dropped);
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            let p = theme::palette(ctx);
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            painter.rect_filled(screen, 0.0, p.accent.gamma_multiply(0.10));
            painter.rect_stroke(screen.shrink(6.0), CornerRadius::same(12), Stroke::new(3.0, p.accent), egui::StrokeKind::Inside);
            let text = match &self.bucket {
                _ if self.read_only() => "Esta conta está em somente leitura".to_string(),
                Some(b) => format!("Enviar para {}", if self.prefix.is_empty() { b.clone() } else { self.prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string() }),
                None => "Abra um bucket para enviar arquivos".to_string(),
            };
            let pill = Rect::from_center_size(screen.center(), vec2(320.0, 60.0));
            painter.rect_filled(pill, CornerRadius::same(14), p.sheet);
            painter.text(pill.center(), Align2::CENTER_CENTER, text, theme::semibold(15.0), p.text);
        }
    }

    fn toasts_overlay(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        let p = theme::palette(ctx);
        let screen = ctx.content_rect();
        let mut y = screen.bottom() - 46.0;
        let mut dismiss = None;
        let mut undo_clicked = None;
        let mut hovered = false;
        for (i, t) in self.toasts.iter().enumerate().rev() {
            let (glyph, color) = match t.kind {
                ToastKind::Info => (icon::INFO, p.accent),
                ToastKind::Success => (egui_phosphor::fill::CHECK_CIRCLE, p.success),
                ToastKind::Error => (egui_phosphor::fill::WARNING_CIRCLE, p.danger),
            };
            let resp = egui::Area::new(egui::Id::unique(("toast", i)))
                .order(egui::Order::Tooltip)
                .pivot(Align2::CENTER_BOTTOM)
                .fixed_pos(pos2(screen.center().x, y))
                .interactable(true)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(p.sheet)
                        .stroke(Stroke::new(1.0, p.separator))
                        .corner_radius(CornerRadius::same(18))
                        .inner_margin(Margin::symmetric(16, 9))
                        .shadow(ctx.global_style().visuals.popup_shadow)
                        .show(ui, |ui| {
                            ui.set_max_width(560.0);
                            ui.horizontal(|ui| {
                                let f = if matches!(t.kind, ToastKind::Info) { theme::ic(16.0) } else { theme::icon_fill(16.0) };
                                ui.label(RichText::new(glyph).font(f).color(color));
                                ui.add(egui::Label::new(RichText::new(&t.text).color(p.text)).wrap());
                                if t.undo {
                                    ui.add_space(6.0);
                                    if ui
                                        .add(egui::Button::new(RichText::new("Desfazer").font(theme::semibold(13.0)).color(p.accent)).frame(false))
                                        .clicked()
                                    {
                                        undo_clicked = Some(i);
                                    }
                                }
                            });
                        });
                })
                .response;
            if resp.interact(Sense::click()).clicked() {
                dismiss = Some(i);
            }
            hovered |= resp.hovered();
            y -= resp.rect.height() + 8.0;
        }
        if let Some(i) = undo_clicked {
            self.toasts.remove(i);
            self.undo_last();
        } else if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
        let next = self.toasts.iter().map(|t| t.until).min();
        if let Some(n) = next {
            ctx.request_repaint_after(n.saturating_duration_since(Instant::now()));
        }
        if hovered {
            // Keep notifications on screen while the pointer is over them.
            for t in &mut self.toasts {
                t.until = t.until.max(Instant::now() + Duration::from_millis(800));
            }
        }
    }

    // -- sheets -------------------------------------------------------------

    fn sheet<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> egui::ModalResponse<R> {
        let area = egui::Modal::default_area(egui::Id::unique(id)).anchor(Align2::CENTER_TOP, vec2(0.0, 70.0));
        egui::Modal::new(egui::Id::unique(id))
            .area(area)
            .frame(theme::sheet_frame(ctx))
            .backdrop_color(Color32::from_black_alpha(if theme::palette(ctx).dark { 110 } else { 60 }))
            .show(ctx, |ui| {
                ui.set_width(width);
                add(ui)
            })
    }

    fn sheets(&mut self, ctx: &egui::Context) {
        self.accounts_sheet_ui(ctx);
        self.input_sheet(ctx);
        self.confirm_sheet(ctx);
        self.share_sheet(ctx);
        self.sync_sheet(ctx);
        self.quicklook_ui(ctx);
    }

    fn accounts_sheet_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.accounts_sheet else { return };
        let p = theme::palette(ctx);
        let mut save = false;
        let mut cancel = false;
        let mut test = None;
        Self::sheet(ctx, "accounts", 640.0, |ui| {
            ui.label(RichText::new("Contas").font(theme::bold(17.0)).color(p.text));
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                // Source list with +/− below, like macOS settings.
                ui.vertical(|ui| {
                    egui::Frame::NONE
                        .fill(p.content)
                        .stroke(Stroke::new(1.0, p.separator))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(4))
                        .show(ui, |ui| {
                            ui.set_width(190.0);
                            ui.set_min_height(290.0);
                            egui::ScrollArea::vertical().max_height(290.0).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                for (i, a) in d.list.iter().enumerate() {
                                    let glyph = match a.kind {
                                        AccountKind::Aws => icon::CLOUD,
                                        AccountKind::Compatible => icon::PLUGS,
                                    };
                                    let name = if a.name.trim().is_empty() { "Sem nome" } else { a.name.as_str() };
                                    if theme::sidebar_item(ui, glyph, None, name, d.selected == i).clicked() {
                                        d.selected = i;
                                        d.test_result = None;
                                    }
                                }
                            });
                        });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if theme::tool_button(ui, icon::PLUS, "Adicionar conta", true).clicked() {
                            d.list.push(Account::new_blank());
                            d.selected = d.list.len() - 1;
                            d.test_result = None;
                        }
                        if theme::tool_button(ui, icon::MINUS, "Remover conta do Any Browser", !d.list.is_empty()).clicked() {
                            d.list.remove(d.selected);
                            d.selected = d.selected.min(d.list.len().saturating_sub(1));
                            d.test_result = None;
                        }
                    });
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    let Some(a) = d.list.get_mut(d.selected) else {
                        ui.add_space(100.0);
                        ui.label(RichText::new("Clique em + para adicionar uma conta.").color(p.secondary));
                        return;
                    };
                    let lw = 96.0;
                    let fw = 300.0;
                    theme::form_row(ui, "Nome:", lw, |ui| {
                        theme::text_field(ui, &mut a.name, "Minha conta", fw);
                    });
                    theme::form_row(ui, "Serviço:", lw, |ui| {
                        let mut k = a.kind;
                        if theme::segmented(ui, &mut k, &[(AccountKind::Aws, "Amazon S3"), (AccountKind::Compatible, "Compatível com S3")]) {
                            a.kind = k;
                            if k == AccountKind::Compatible && a.endpoint.is_empty() {
                                a.path_style = true;
                            }
                        }
                    });
                    if a.kind == AccountKind::Compatible {
                        theme::form_row(ui, "Endpoint:", lw, |ui| {
                            theme::text_field(ui, &mut a.endpoint, "https://s3.exemplo.com", fw);
                        });
                    }
                    theme::form_row(ui, "Região:", lw, |ui| {
                        theme::text_field(ui, &mut a.region, "us-east-1", fw);
                    });
                    theme::form_row(ui, "Access key:", lw, |ui| {
                        theme::text_field(ui, &mut a.access_key, "AKIA…", fw);
                    });
                    theme::form_row(ui, "Secret key:", lw, |ui| {
                        theme::text_field_ext(ui, &mut a.secret, "", fw - 34.0, !d.show_secret);
                        let g = if d.show_secret { icon::EYE_SLASH } else { icon::EYE };
                        if theme::tool_button(ui, g, if d.show_secret { "Ocultar" } else { "Mostrar" }, true).clicked() {
                            d.show_secret = !d.show_secret;
                        }
                    });
                    if a.kind == AccountKind::Compatible {
                        theme::form_row(ui, "", lw, |ui| {
                            ui.checkbox(&mut a.path_style, "Endereço no estilo caminho (path-style)");
                        });
                    }
                    theme::form_row(ui, "", lw, |ui| {
                        ui.checkbox(&mut a.read_only, "Somente leitura")
                            .on_hover_text("Permite ver e baixar. Não deixa enviar, renomear, criar nem apagar.");
                    });
                    ui.add_space(8.0);
                    theme::form_row(ui, "", lw, |ui| {
                        if ui.add_enabled(!d.testing, egui::Button::new("Testar conexão")).clicked() {
                            test = Some(a.clone());
                        }
                        if d.testing {
                            ui.add(egui::Spinner::new().size(14.0));
                        }
                    });
                    if let Some(r) = &d.test_result {
                        theme::form_row(ui, "", lw, |ui| {
                            let (g, c, t) = match r {
                                Ok(m) => (egui_phosphor::fill::CHECK_CIRCLE, p.success, m.as_str()),
                                Err(e) => (egui_phosphor::fill::WARNING_CIRCLE, p.danger, e.as_str()),
                            };
                            ui.label(RichText::new(g).font(theme::icon_fill(14.0)).color(c));
                            // Some servers answer with pages of text.
                            ui.vertical(|ui| {
                                egui::ScrollArea::vertical().max_height(TEST_RESULT_MAX).show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(t).small().color(p.secondary)).wrap());
                                });
                            });
                        });
                    }
                    ui.add_space(6.0);
                    theme::form_row(ui, "", lw, |ui| {
                        ui.label(
                            RichText::new("A secret key é guardada no cofre de senhas do sistema.")
                                .small()
                                .color(p.tertiary),
                        );
                    });
                });
            });
            ui.add_space(14.0);
            theme::sheet_footer(ui, |ui| {
                if theme::primary_button(ui, "Salvar", true).clicked() {
                    save = true;
                }
                if theme::secondary_button(ui, "Cancelar").clicked() {
                    cancel = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if let Some(account) = test {
            d.testing = true;
            d.test_result = None;
            self.spawn(async move {
                let s = Session::new(account);
                Msg::TestConnection(s.list_buckets().await.map(|b| b.len()))
            });
        }
        if save {
            let Some(d) = &mut self.accounts_sheet else { return };
            let mut list = d.list.clone();
            let selected = d.selected;
            match accounts::save(&mut list) {
                Ok(()) => {
                    let plain = list.iter().any(|a| a.secret_in_plain_text());
                    let old = std::mem::replace(&mut self.accounts, list);
                    self.accounts_sheet = None;
                    self.accounts_changed(old, Some(selected));
                    if plain {
                        self.toast_error("Cofre de senhas indisponível: a secret key foi salva no arquivo de configuração.");
                    }
                }
                Err(e) => {
                    d.test_result = Some(Err(format!("Não foi possível salvar: {e:#}")));
                }
            }
        } else if cancel {
            self.accounts_sheet = None;
        }
    }

    fn input_sheet(&mut self, ctx: &egui::Context) {
        let Some(inp) = &mut self.input else { return };
        let p = theme::palette(ctx);
        let mut done = false;
        let mut cancel = false;
        Self::sheet(ctx, "input", 360.0, |ui| {
            ui.label(RichText::new(&inp.title).font(theme::bold(15.0)).color(p.text));
            ui.add_space(4.0);
            ui.label(RichText::new(&inp.message).color(p.secondary));
            ui.add_space(10.0);
            let r = theme::text_field(ui, &mut inp.value, "", ui.available_width());
            if inp.focus {
                r.request_focus();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(inp.value.chars().count()),
                    )));
                    state.store(ui.ctx(), r.id);
                }
                inp.focus = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                done = true;
            }
            ui.add_space(14.0);
            theme::sheet_footer(ui, |ui| {
                if theme::primary_button(ui, &inp.button, !inp.value.trim().is_empty()).clicked() {
                    done = true;
                }
                if theme::secondary_button(ui, "Cancelar").clicked() {
                    cancel = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if done && !inp.value.trim().is_empty() {
            if let Some(inp) = self.input.take() {
                self.run_input(inp.action, inp.value);
            }
        } else if cancel {
            self.input = None;
        }
    }

    fn confirm_sheet(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let p = theme::palette(ctx);
        let mut yes = false;
        let mut no = false;
        Self::sheet(ctx, "confirm", 380.0, |ui| {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(egui_phosphor::fill::WARNING).font(theme::icon_fill(40.0)).color(p.warning));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(&c.title).font(theme::bold(14.0)).color(p.text)).wrap());
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(&c.text).color(p.secondary)).wrap());
                });
            });
            ui.add_space(16.0);
            theme::sheet_footer(ui, |ui| {
                if theme::destructive_button(ui, &c.button).clicked() {
                    yes = true;
                }
                if theme::secondary_button(ui, "Cancelar").clicked() {
                    no = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            no = true;
        }
        if ctx.input(|i| i.key_pressed(Key::Enter)) {
            yes = true;
        }
        if yes {
            if let Some(c) = self.confirm.take() {
                self.run_confirmed(c.action);
            }
        } else if no {
            self.confirm = None;
        }
    }

    fn share_sheet(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.share else { return };
        let p = theme::palette(ctx);
        let mut regenerate = false;
        let mut copy = None;
        let mut close = false;
        Self::sheet(ctx, "share", 460.0, |ui| {
            ui.label(RichText::new("Compartilhar link").font(theme::bold(15.0)).color(p.text));
            ui.add_space(2.0);
            ui.add(egui::Label::new(RichText::new(s.key.rsplit('/').next().unwrap_or(&s.key)).color(p.secondary)).truncate());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label("Expira em:");
                let mut h = s.hours;
                if theme::segmented(ui, &mut h, &[(1, "1 hora"), (24, "1 dia"), (72, "3 dias"), (168, "7 dias")]) {
                    s.hours = h;
                    regenerate = true;
                }
            });
            ui.add_space(10.0);
            egui::Frame::NONE
                .fill(p.content)
                .stroke(Stroke::new(1.0, p.separator))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(64.0);
                    if s.loading {
                        ui.add(egui::Spinner::new().color(p.tertiary));
                    } else if let Some(e) = &s.error {
                        ui.label(RichText::new(e).color(p.danger));
                    } else if let Some(url) = &s.url {
                        ui.add(egui::Label::new(RichText::new(url).monospace().size(11.0).color(p.secondary)).wrap());
                    }
                });
            ui.add_space(6.0);
            ui.label(RichText::new("Qualquer pessoa com o link pode baixar o arquivo até ele expirar.").small().color(p.tertiary));
            ui.add_space(14.0);
            theme::sheet_footer(ui, |ui| {
                if theme::primary_button(ui, "Copiar link", s.url.is_some()).clicked() {
                    copy = s.url.clone();
                }
                if theme::secondary_button(ui, "Fechar").clicked() {
                    close = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        if let Some(url) = copy {
            self.ctx.copy_text(url);
            self.share = None;
            self.toast_ok("Link copiado");
            return;
        }
        if regenerate {
            self.generate_link();
        }
        if close {
            self.share = None;
        }
    }

    fn sync_sheet(&mut self, ctx: &egui::Context) {
        let ro = self.read_only();
        let Some(s) = &mut self.sync else { return };
        let p = theme::palette(ctx);
        let mut analyze = false;
        let mut run = false;
        let mut close = false;
        let remote = format!("{}/{}", self.bucket.as_deref().unwrap_or_default(), self.prefix);
        Self::sheet(ctx, "sync", 560.0, |ui| {
            ui.label(RichText::new("Sincronizar pasta").font(theme::bold(15.0)).color(p.text));
            ui.add_space(12.0);
            let lw = 110.0;
            theme::form_row(ui, "Neste computador:", lw, |ui| {
                theme::text_field(ui, &mut s.local, "Escolha uma pasta", 320.0);
                if ui.button("Escolher…").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        s.local = d.display().to_string();
                        s.plan = None;
                    }
                }
            });
            theme::form_row(ui, "No bucket:", lw, |ui| {
                ui.label(RichText::new(remote.as_str()).color(p.secondary));
            });
            theme::form_row(ui, "Direção:", lw, |ui| {
                if ro {
                    ui.label(RichText::new("Bucket → Computador (conta somente leitura)").color(p.secondary));
                    return;
                }
                let mut d = s.direction;
                if theme::segmented(ui, &mut d, &[(SyncDirection::LocalToRemote, "Computador → Bucket"), (SyncDirection::RemoteToLocal, "Bucket → Computador")]) {
                    s.direction = d;
                    s.plan = None;
                }
            });
            theme::form_row(ui, "", lw, |ui| {
                if theme::switch(ui, &mut s.delete_extra).changed() {
                    s.plan = None;
                }
                ui.label("Apagar no destino o que não existe na origem");
            });
            ui.add_space(10.0);
            if let Some(e) = &s.error {
                ui.label(RichText::new(e).color(p.danger));
            }
            if s.planning {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0));
                    ui.label(RichText::new("Comparando arquivos…").color(p.secondary));
                });
            }
            if let Some(plan) = &s.plan {
                theme::separator(ui);
                ui.add_space(6.0);
                if plan.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(egui_phosphor::fill::CHECK_CIRCLE).font(theme::icon_fill(16.0)).color(p.success));
                        ui.label("Tudo em dia. Nada para sincronizar.");
                    });
                } else {
                    let bytes: u64 = plan.iter().filter(|a| matches!(a.kind, ActionKind::Upload | ActionKind::Download)).map(|a| a.size).sum();
                    ui.label(RichText::new(format!("{} alteração(ões) — {} para transferir", plan.len(), fmt_size(bytes))).color(p.text));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for a in plan.iter().take(2000) {
                            ui.horizontal(|ui| {
                                let (g, c) = match a.kind {
                                    ActionKind::Upload => (icon::TRAY_ARROW_UP, p.accent),
                                    ActionKind::Download => (icon::TRAY_ARROW_DOWN, p.accent),
                                    _ => (icon::TRASH, p.danger),
                                };
                                ui.label(RichText::new(g).font(theme::ic(14.0)).color(c));
                                ui.add(egui::Label::new(RichText::new(&a.rel).color(p.text)).truncate());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(format!("{} · {}", a.reason, fmt_size(a.size))).small().color(p.secondary));
                                });
                            });
                        }
                        if plan.len() > 2000 {
                            ui.label(RichText::new(format!("… e mais {}", plan.len() - 2000)).color(p.secondary));
                        }
                    });
                }
            }
            ui.add_space(14.0);
            theme::sheet_footer(ui, |ui| {
                let ready = s.plan.as_ref().is_some_and(|p| !p.is_empty());
                if ready {
                    if theme::primary_button(ui, "Sincronizar", true).clicked() {
                        run = true;
                    }
                } else if theme::primary_button(ui, "Comparar", !s.planning && !s.local.trim().is_empty()).clicked() {
                    analyze = true;
                }
                if theme::secondary_button(ui, "Cancelar").clicked() {
                    close = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        let deletes = s.plan.as_ref().map(|p| p.iter().filter(|a| matches!(a.kind, ActionKind::DeleteLocal | ActionKind::DeleteRemote)).count()).unwrap_or(0);
        if analyze {
            self.start_sync_plan();
        }
        if run {
            if deletes > 0 {
                self.confirm = Some(Confirm {
                    title: format!("Apagar {deletes} arquivo(s) no destino?"),
                    text: "A sincronização vai apagar arquivos que não existem na origem. Esta ação não pode ser desfeita.".into(),
                    button: "Sincronizar".into(),
                    action: ConfirmAction::RunSync,
                });
            } else {
                self.run_sync();
            }
        }
        if close {
            self.sync = None;
        }
    }

    fn quicklook_ui(&mut self, ctx: &egui::Context) {
        let Some(q) = &self.quicklook else { return };
        let p = theme::palette(ctx);
        let screen = ctx.content_rect();
        let size = vec2((screen.width() * 0.72).max(420.0), (screen.height() * 0.78).max(320.0));
        let mut close = false;
        let mut open_it = false;
        let mut download = false;
        let modal = egui::Modal::new(egui::Id::unique("quicklook"))
            .frame(
                egui::Frame::NONE
                    .fill(p.sheet)
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, p.separator))
                    .inner_margin(Margin::same(0))
                    .shadow(ctx.global_style().visuals.window_shadow),
            )
            .backdrop_color(Color32::from_black_alpha(90))
            .show(ctx, |ui| {
                ui.set_width(size.x);
                ui.set_height(size.y);
                // Title bar.
                egui::Frame::NONE.inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if theme::tool_button(ui, icon::X, "Fechar (Espaço)", true).clicked() {
                            close = true;
                        }
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(&q.name).font(theme::semibold(13.0)).color(p.text)).truncate());
                        ui.label(RichText::new(fmt_size(q.size)).small().color(p.secondary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Abrir").clicked() {
                                open_it = true;
                            }
                            if theme::tool_button(ui, icon::TRAY_ARROW_DOWN, "Baixar…", true).clicked() {
                                download = true;
                            }
                        });
                    });
                });
                theme::separator(ui);
                let body = ui.available_rect_before_wrap();
                ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink(12.0)), |ui| match &q.content {
                    PreviewContent::Loading => {
                        ui.centered_and_justified(|ui| {
                            ui.add(egui::Spinner::new().size(28.0).color(p.tertiary));
                        });
                    }
                    PreviewContent::Image(uri) => {
                        ui.centered_and_justified(|ui| {
                            ui.add(egui::Image::new(uri.clone()).fit_to_exact_size(ui.available_size()).maintain_aspect_ratio(true).corner_radius(4));
                        });
                    }
                    PreviewContent::Text(text, truncated) => {
                        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(text.as_str()).monospace().size(12.0).color(p.text)).extend());
                            if *truncated {
                                ui.add_space(8.0);
                                ui.label(RichText::new("… pré-visualização limitada aos primeiros 256 KB").small().color(p.tertiary));
                            }
                        });
                    }
                    PreviewContent::None(msg) => {
                        ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Center), |ui| {
                            ui.add_space(ui.available_height() * 0.3);
                            let (g, c) = theme::file_glyph(&q.name);
                            theme::big_icon(ui, g, 72.0, c.unwrap_or(p.secondary));
                            ui.add_space(8.0);
                            ui.label(RichText::new(&q.name).font(theme::semibold(15.0)).color(p.text));
                            ui.label(RichText::new(format!("{} — {}", theme::kind_label(&q.name, false), fmt_size(q.size))).color(p.secondary));
                            if !msg.is_empty() {
                                ui.add_space(4.0);
                                ui.label(RichText::new(msg).small().color(p.tertiary));
                            }
                        });
                    }
                });
            });
        if modal.should_close() {
            close = true;
        }
        let entry = self.selected_entries().into_iter().next();
        if open_it {
            if let Some(e) = &entry {
                self.open_file(e);
            }
            close = true;
        }
        if download {
            close = true;
            self.download_selected();
        }
        if close {
            if let Some(old) = self.quicklook.take() {
                self.forget_preview(&old);
            }
        }
    }
}

// ---------------------------------------------------------------------------

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let p = theme::palette(&ctx);
        self.handle_messages();
        // Keep `view` in step with `entries` before anything reads it.
        self.rebuild_view();
        self.update_inspector_target();
        self.demo_tick(&ctx);

        egui::Panel::top("toolbar")
            .exact_size(52.0)
            .frame(egui::Frame::NONE.fill(p.toolbar).inner_margin(Margin::symmetric(10, 0)).stroke(Stroke::NONE))
            .show(ui, |ui| self.toolbar(ui));
        // Toolbar hairline.
        {
            let r = ui.available_rect_before_wrap();
            ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.separator));
        }
        if self.tabs.len() > 1 {
            egui::Panel::top("tabbar")
                .exact_size(28.0)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.tab_bar(ui));
        }
        egui::Panel::bottom("pathbar")
            .exact_size(26.0)
            .frame(egui::Frame::NONE.fill(p.content).stroke(Stroke::new(1.0, p.separator)))
            .show(ui, |ui| self.path_bar(ui));
        if self.show_sidebar {
            egui::Panel::left("sidebar")
                .resizable(true)
                .default_size(220.0)
                .size_range(160.0..=360.0)
                .frame(egui::Frame::NONE.fill(p.sidebar).inner_margin(Margin::symmetric(10, 0)).stroke(Stroke::new(1.0, p.separator)))
                .show(ui, |ui| self.sidebar(ui));
        }
        if self.show_inspector {
            egui::Panel::right("inspector")
                .resizable(true)
                .default_size(290.0)
                .size_range(240.0..=460.0)
                .frame(egui::Frame::NONE.fill(p.sidebar).inner_margin(Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, p.separator)))
                .show(ui, |ui| self.inspector_panel(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.content))
            .show(ui, |ui| self.file_list(ui));

        self.sheets(&ctx);
        self.keyboard(&ctx);
        self.dropped_files(&ctx);
        self.drag_overlay(&ctx);
        self.toasts_overlay(&ctx);
    }
}

// ---------------------------------------------------------------------------
// helpers

/// Which account to connect to after the account list was edited: a new one
/// that is selected, the open one if how it connects changed, or, with none
/// open, the selected one if it was changed. `None` leaves things as they are.
fn connect_after_edit(old: &[Account], new: &[Account], current: Option<&str>, selected: Option<usize>) -> Option<usize> {
    let changed = |i: &usize| !old.iter().any(|o| o.same_connection(&new[*i]));
    let selected = selected.filter(|&i| i < new.len());
    if let Some(i) = selected.filter(|&i| !old.iter().any(|o| o.id == new[i].id)) {
        return Some(i);
    }
    match current.and_then(|id| new.iter().position(|a| a.id == id)) {
        Some(i) => Some(i).filter(changed),
        // The open account was just removed: do not jump to another one.
        None if current.is_some() => None,
        None => selected.filter(changed),
    }
}

/// Turns clicks on an item into actions, the same way in every view.
fn item_response(resp: &egui::Response, vi: usize, selected: bool, n_selected: usize, renaming: bool, actions: &mut Vec<ItemAction>) {
    if resp.double_clicked() {
        actions.push(ItemAction::Open(vi));
    } else if resp.clicked() {
        let mods = resp.ctx.input(|i| i.modifiers);
        // Clicking an already selected item starts a rename, as in Finder.
        if selected && !mods.any() && n_selected == 1 && !renaming {
            actions.push(ItemAction::Rename(vi));
        } else {
            actions.push(ItemAction::Click(vi, mods));
        }
    }
    if resp.secondary_clicked() {
        actions.push(ItemAction::Menu(vi));
    }
    if resp.drag_started() {
        actions.push(ItemAction::Drag(vi));
    }
}

/// The text field for renaming in place. Returns `Some(true)` to commit and
/// `Some(false)` to cancel.
fn rename_editor(ui: &mut Ui, r: &mut Rename, width: f32) -> Option<bool> {
    let resp = ui.add(
        egui::TextEdit::singleline(&mut r.text)
            .desired_width(width)
            .margin(Margin::symmetric(4, 1)),
    );
    if r.focus {
        resp.request_focus();
        // Select the name without the extension, like Finder.
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
            let stem = if r.is_dir {
                r.text.chars().count()
            } else {
                r.text
                    .rfind('.')
                    .filter(|&i| i > 0)
                    .map(|i| r.text[..i].chars().count())
                    .unwrap_or(r.text.chars().count())
            };
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(stem),
            )));
            state.store(ui.ctx(), resp.id);
        }
        r.focus = false;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        Some(false)
    } else if resp.lost_focus() {
        Some(true)
    } else {
        None
    }
}

fn inspector_header(ui: &mut Ui, p: &Palette, glyph: &str, color: Option<Color32>, fill: bool, title: &str, subtitle: &str) {
    ui.vertical_centered(|ui| {
        let font = if fill { theme::icon_fill(56.0) } else { theme::ic(56.0) };
        ui.label(RichText::new(glyph).font(font).color(color.unwrap_or(p.secondary)));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(14.0)).color(p.text)).wrap().halign(Align::Center));
        ui.label(RichText::new(subtitle).small().color(p.secondary));
    });
}

fn info_grid(ui: &mut Ui, p: &Palette, id: &str, f: impl FnOnce(&mut dyn FnMut(&str, String))) {
    let width = ui.available_width();
    egui::Grid::new(id).num_columns(2).spacing([10.0, 7.0]).min_col_width(70.0).show(ui, |ui| {
        let mut row = |k: &str, v: String| {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.label(RichText::new(k).small().color(p.secondary));
            });
            ui.add(egui::Label::new(RichText::new(v).small().color(p.text)).wrap().selectable(true));
            ui.end_row();
        };
        let _ = width;
        f(&mut row);
    });
}

fn menu_item(ui: &mut Ui, label: &str, shortcut: Option<String>) -> bool {
    let mut b = egui::Button::new(label).frame(false);
    if let Some(s) = shortcut {
        b = b.shortcut_text(RichText::new(s).color(theme::palette(ui.ctx()).tertiary));
    }
    let clicked = ui.add(b).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// Shortcut text in the platform's style: ⌘⇧N on macOS, Ctrl+Shift+N elsewhere.
fn sc(cmd: bool, shift: bool, key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("{}{}{}", if shift { "⇧" } else { "" }, if cmd { "⌘" } else { "" }, key)
    } else {
        let mut s = String::new();
        if cmd {
            s.push_str("Ctrl+");
        }
        if shift {
            s.push_str("Shift+");
        }
        s.push_str(key);
        s
    }
}

fn enter_label() -> String {
    if cfg!(target_os = "macos") { "↩".into() } else { "Enter".into() }
}

fn delete_label() -> String {
    if cfg!(target_os = "macos") { "⌘⌫".into() } else { "Delete".into() }
}

fn fmt_size(n: u64) -> String {
    // Finder uses decimal units (1 KB = 1000 bytes).
    if n < 1000 {
        return if n == 1 { "1 byte".into() } else { format!("{n} bytes") };
    }
    let units = ["KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64 / 1000.0;
    let mut u = 0;
    while v >= 1000.0 && u < units.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    let s = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {}", s.replace('.', ","), units[u])
}

fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

fn fmt_eta(secs: f64) -> String {
    let s = secs.round() as u64;
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min", s.div_ceil(60))
    } else {
        format!("{} h {} min", s / 3600, (s % 3600) / 60)
    }
}

/// "Hoje 14:02", "Ontem 09:10", or "12 de mar. de 2025 18:40", like Finder.
fn fmt_date(d: chrono::DateTime<chrono::Utc>) -> String {
    use chrono::Datelike;
    let local = d.with_timezone(&chrono::Local);
    let today = chrono::Local::now().date_naive();
    let date = local.date_naive();
    let time = local.format("%H:%M");
    if date == today {
        format!("Hoje {time}")
    } else if Some(date) == today.pred_opt() {
        format!("Ontem {time}")
    } else {
        const M: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
        format!("{} de {} de {} {time}", local.day(), M[local.month0() as usize], local.year())
    }
}

fn permission_label(p: &str) -> &str {
    match p {
        "FULL_CONTROL" => "Controle total",
        "READ" => "Leitura",
        "WRITE" => "Gravação",
        "READ_ACP" => "Ler permissões",
        "WRITE_ACP" => "Alterar permissões",
        other => other,
    }
}

fn same_meta(a: &ObjectProps, b: &ObjectProps) -> bool {
    a.content_type == b.content_type
        && a.cache_control == b.cache_control
        && a.content_disposition == b.content_disposition
        && a.content_encoding == b.content_encoding
        && a.metadata == b.metadata
}

/// "foto.jpg" -> "foto cópia.jpg", folders "x/" -> "x cópia/".
/// The folder an item is in ("" for the bucket's top level).
fn parent_of(key: &str) -> String {
    let t = key.trim_end_matches('/');
    match t.rfind('/') {
        Some(i) => t[..=i].to_string(),
        None => String::new(),
    }
}

fn copy_name(key: &str) -> String {
    if let Some(stripped) = key.strip_suffix('/') {
        return format!("{stripped} cópia/");
    }
    let (dir, name) = match key.rfind('/') {
        Some(i) => (&key[..=i], &key[i + 1..]),
        None => ("", key),
    };
    match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => format!("{dir}{} cópia{}", &name[..i], &name[i..]),
        None => format!("{dir}{name} cópia"),
    }
}

enum PreviewKind {
    Image,
    Text,
    Unknown,
}

fn preview_kind(name: &str) -> PreviewKind {
    let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => PreviewKind::Image,
        "txt" | "md" | "log" | "csv" | "json" | "xml" | "yml" | "yaml" | "toml" | "ini" | "html" | "htm" | "css"
        | "js" | "ts" | "tsx" | "jsx" | "rs" | "py" | "go" | "java" | "c" | "cpp" | "h" | "sh" | "sql" | "env"
        | "conf" | "cfg" | "tsv" => PreviewKind::Text,
        _ => PreviewKind::Unknown,
    }
}

fn preview_from_bytes(ctx: &egui::Context, name: &str, bytes: Vec<u8>, total: u64, counter: u64) -> PreviewContent {
    match preview_kind(name) {
        PreviewKind::Image => {
            let uri = format!("bytes://preview/{counter}/{name}");
            ctx.include_bytes(uri.clone(), bytes);
            PreviewContent::Image(uri)
        }
        _ => {
            let sample = &bytes[..bytes.len().min(4096)];
            let binary = sample.iter().filter(|&&b| b == 0).count() > 0
                || std::str::from_utf8(sample).is_err() && String::from_utf8_lossy(sample).matches('\u{FFFD}').count() > 8;
            if binary {
                PreviewContent::None(String::new())
            } else {
                let truncated = total > bytes.len() as u64;
                PreviewContent::Text(String::from_utf8_lossy(&bytes).into_owned(), truncated)
            }
        }
    }
}

async fn download_version_to(session: &Session, bucket: &str, key: &str, version: &str, path: &std::path::Path) -> Result<()> {
    use crate::s3::S3Ctx;
    use tokio::io::AsyncWriteExt;
    let client = session.client(bucket).await;
    let mut resp = client.get_object().bucket(bucket).key(key).version_id(version).send().await.s3()?;
    let mut file = tokio::fs::File::create(path).await?;
    while let Some(chunk) = resp.body.next().await {
        let chunk = chunk.map_err(|e| anyhow::anyhow!("{e}"))?;
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

/// Natural sort: "file2" before "file10".
fn natord(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    bi.next();
                }
                let (na, nb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;

    #[test]
    fn sizes_like_finder() {
        assert_eq!(fmt_size(0), "0 bytes");
        assert_eq!(fmt_size(999), "999 bytes");
        assert_eq!(fmt_size(1500), "1,5 KB");
        assert_eq!(fmt_size(20_971_643), "21 MB");
    }

    fn account(id: &str) -> Account {
        Account { id: id.into(), access_key: "k".into(), secret: "s".into(), ..Default::default() }
    }

    #[test]
    fn connects_only_when_needed() {
        let old = vec![account("a"), account("b")];
        // Nothing changed, another account selected: stay.
        assert_eq!(connect_after_edit(&old, &old, Some("a"), Some(1)), None);
        assert_eq!(connect_after_edit(&old, &old, None, Some(1)), None);
        // Name and read-only do not need a new connection.
        let mut new = old.clone();
        new[0].name = "Outro nome".into();
        new[0].read_only = true;
        assert_eq!(connect_after_edit(&old, &new, Some("a"), Some(0)), None);
        // The open account's key changed, whatever is selected.
        new[0].secret = "other".into();
        assert_eq!(connect_after_edit(&old, &new, Some("a"), Some(1)), Some(0));
        // Disconnected: connect to the account that was edited.
        assert_eq!(connect_after_edit(&old, &new, None, Some(0)), Some(0));
        // A new account.
        new.push(account("c"));
        assert_eq!(connect_after_edit(&old, &new, Some("b"), Some(2)), Some(2));
        // The open account was removed; the list may be empty.
        assert_eq!(connect_after_edit(&old, &old[1..], Some("a"), Some(0)), None);
        assert_eq!(connect_after_edit(&old, &[], Some("a"), Some(0)), None);
    }

    /// A sheet that grew for a long error goes back to its size without it.
    #[test]
    fn sheet_shrinks_back() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let height = |extra: f32| {
            let mut h = 0.0;
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 900.0))),
                    ..Default::default()
                };
                let mut out = 0.0;
                let output = ctx.run_ui(input, |ui| {
                    let r = App::sheet(ui.ctx(), "test", 300.0, |ui| {
                        ui.add_space(100.0 + extra);
                        theme::sheet_footer(ui, |ui| ui.button("Salvar"));
                    });
                    out = r.response.rect.height();
                });
                output.drop_without_applying_deltas();
                h = out;
            }
            h
        };
        let small = height(0.0);
        assert!(height(400.0) >= small + 399.0);
        assert!((height(0.0) - small).abs() < 1.0);
    }

    #[test]
    fn copy_names() {
        assert_eq!(copy_name("a/foto.jpg"), "a/foto cópia.jpg");
        assert_eq!(copy_name("a/pasta/"), "a/pasta cópia/");
        assert_eq!(copy_name(".env"), ".env cópia");
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "file2", "File1"];
        v.sort_by(|a, b| natord(a, b));
        assert_eq!(v, vec!["File1", "file2", "file10"]);
    }
}
