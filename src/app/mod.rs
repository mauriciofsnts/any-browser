//! The main window, laid out like the macOS Finder: a unified toolbar, a
//! sidebar with accounts and buckets, the list view, an inspector on the right,
//! a path bar at the bottom, sheets for dialogs and HUD-style notifications.

mod browse;
mod chrome;
mod demo;
mod file_ops;
mod input;
mod inspector;
mod preview;
mod session;
mod sheets;
mod state;
mod tabs;
mod views;
mod visited;

use crate::core::accounts::{self, Account, AccountKind};
use crate::core::s3::{BucketInfo, Entry, GrantInfo, ObjectProps, Session, VersionInfo};
use crate::core::sync::Action;
use crate::core::transfer::{self, Direction, Manager, Status};
use crate::core::trash;
use crate::i18n::{self, Lang};
use crate::ui::theme;
use crate::ui::widgets::Toasts;
use anyhow::Result;
use chrome::TransfersPanel;
use demo::Demo;
use eframe::egui::{self, Margin, Stroke, Ui};
use preview::{THUMB_DOWNLOADS, preview_from_bytes};
use state::{
    AccountsSheet, Clip, Confirm, HeldList, Input, Inspector, PreviewContent, QuickLook, Rename, SearchScope,
    ShareSheet, SortColumn, SyncSheet, TabState, Thumb, UiState, UndoOp, ViewMode,
    ui_state_path,
};
use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use visited::Visited;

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
    /// A file dialog was closed; `None` if nothing was chosen.
    Picked(Option<Picked>),
}

/// What to do with the files chosen in a dialog.
type Picked = Box<dyn FnOnce(&mut App) + Send>;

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
    listing_since: Instant,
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
    /// Why the open folder or search has nothing to show. Stays while trying
    /// again, until there is an answer.
    list_error: Option<String>,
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
    /// The list being left, still on screen while the next one loads.
    outgoing: Option<HeldList>,
    visited: Visited,
    /// Loading a list with nothing of it to show yet.
    awaiting_list: bool,
    /// Where to scroll the next list drawn, when it is not the one before.
    scroll_start: Option<f32>,
    /// Scroll position of the list view in the last frame.
    list_scroll: f32,

    view_mode: ViewMode,
    /// Items per row in the icon view (for the arrow keys).
    grid_cols: usize,
    /// Scroll position and height of the icon view in the last frame.
    grid_scroll: (f32, f32),
    thumbs: std::collections::HashMap<String, Thumb>,
    thumb_limit: Arc<tokio::sync::Semaphore>,
    /// Off: images show the icon of their type and are not downloaded for it.
    show_thumbnails: bool,
    /// `None` follows the system.
    language: Option<Lang>,
    /// The big preview in the gallery view, and the item waiting to load.
    gallery: Option<QuickLook>,
    gallery_pending: Option<(String, Instant)>,
    /// All tabs; the one in front is `None` here (its state is in `App`).
    tabs: Vec<Option<TabState>>,
    active_tab: usize,

    busy: usize,
    /// A file dialog is open.
    picking: bool,
    toasts: Toasts,

    show_sidebar: bool,
    show_inspector: bool,
    /// The transfers panel, besides the toolbar's popover.
    show_transfers: bool,
    transfers_panel: TransfersPanel,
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

        let state: UiState = std::fs::read_to_string(ui_state_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let language = state.language.as_deref().and_then(Lang::from_locale);
        i18n::set_lang(language.unwrap_or_else(Lang::system));

        let (accounts, load_error) = match accounts::load() {
            Ok(a) => (a, None),
            Err(e) => (Vec::new(), Some(trf!("Could not read the accounts: {e:#}", "Não foi possível ler as contas: {e:#}"))),
        };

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
            listing_since: Instant::now(),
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
            list_error: None,
            stale: false,
            reveal_key: None,
            list_task: None,
            searched: String::new(),
            replace_on_page: false,
            outgoing: None,
            visited: Visited::default(),
            awaiting_list: false,
            scroll_start: None,
            list_scroll: 0.0,
            view_mode: match state.view {
                1 => ViewMode::Icons,
                2 => ViewMode::Gallery,
                _ => ViewMode::List,
            },
            grid_cols: 1,
            grid_scroll: (0.0, 0.0),
            thumbs: std::collections::HashMap::new(),
            thumb_limit: Arc::new(tokio::sync::Semaphore::new(THUMB_DOWNLOADS)),
            show_thumbnails: state.show_thumbnails,
            language,
            gallery: None,
            gallery_pending: None,
            tabs: vec![None],
            active_tab: 0,
            busy: 0,
            picking: false,
            toasts: Toasts::default(),
            show_sidebar: !state.hide_sidebar,
            show_inspector: state.show_inspector,
            show_transfers: state.show_transfers,
            transfers_panel: TransfersPanel::default(),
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
                app.show_transfers = show.contains("queue");
                app.show_sidebar = true;
                app.show_thumbnails = show.contains("thumbs");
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
                if let Some(lang) = env("ANYBROWSER_LANG").and_then(|l| Lang::from_locale(&l)) {
                    app.set_language(Some(lang));
                }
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
                tr!("1 transfer from the last session was resumed", "1 transferência da última sessão foi retomada").to_string()
            } else {
                trf!("{resumed} transfers from the last session were resumed", "{resumed} transferências da última sessão foram retomadas")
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
            show_transfers: self.show_transfers,
            show_thumbnails: self.show_thumbnails,
            view: self.view_mode as u8,
            language: self.language.map(|l| l.code().to_string()),
        };
        if let Ok(text) = serde_json::to_string(&state) {
            let _ = std::fs::create_dir_all(accounts::config_dir());
            let _ = std::fs::write(ui_state_path(), text);
        }
    }

    fn set_language(&mut self, language: Option<Lang>) {
        self.language = language;
        i18n::set_lang(language.unwrap_or_else(Lang::system));
        self.view_dirty = true; // the kinds of files sort by their names
        self.save_ui_state();
    }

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

    /// Waits for a file dialog in the background: waiting on the UI thread
    /// would freeze the window for as long as the dialog is open. The app stays
    /// usable meanwhile, so `then` must not count on the same folder being open.
    fn pick<T: Send + 'static, F: Future<Output = Option<T>> + Send + 'static>(
        &mut self,
        open: impl FnOnce() -> F,
        then: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        if self.picking {
            return;
        }
        self.picking = true;
        // macOS only lets the UI thread open a dialog.
        let dialog = open();
        self.spawn(async move {
            Msg::Picked(dialog.await.map(|chosen| Box::new(move |app: &mut App| then(app, chosen)) as Picked))
        });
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
                            self.toast_error(trf!("Could not list the buckets. {e:#}", "Não foi possível listar os buckets. {e:#}"));
                        }
                    }
                }
                Msg::ListPage { generation, mut entries, next } => {
                    if generation == self.list_generation {
                        self.next_page = next;
                        let cursor_key = self.cursor_key();
                        let replaced = self.replace_on_page;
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
                        if replaced && !self.replace_on_page {
                            // The old positions mean nothing in the new list.
                            let i = cursor_key.and_then(|k| self.entries.iter().position(|e| e.key == k));
                            self.cursor = i.map(|_| 0);
                            self.view = i.into_iter().collect();
                        }
                        self.view_dirty = true;
                        // An empty page is not worth showing: the end of the
                        // listing tells whether the folder is empty.
                        if !self.entries.is_empty() {
                            self.list_error = None;
                            self.drop_outgoing();
                        }
                    }
                }
                Msg::ListDone { generation, result } => {
                    if generation == self.list_generation {
                        self.listing = false;
                        self.awaiting_list = false;
                        self.drop_outgoing();
                        self.view_dirty = true;
                        if std::mem::take(&mut self.replace_on_page) && (result.is_ok() || !self.searched.is_empty()) {
                            self.entries.clear();
                        }
                        self.more_failed = result.is_err();
                        self.list_error = None;
                        match result {
                            Ok(()) => {}
                            Err(e) if self.entries.is_empty() => self.list_error = Some(format!("{e:#}")),
                            Err(e) if !self.searched.is_empty() => self.toast_error(trf!("The search failed. {e:#}", "A busca falhou. {e:#}")),
                            Err(e) => self.toast_error(trf!("Could not open the folder. {e:#}", "Não foi possível abrir a pasta. {e:#}")),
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
                        self.visited.forget_long();
                        self.auto_refresh();
                    }
                    if refresh_buckets {
                        self.load_buckets();
                    }
                }
                Msg::TransferFinished { bucket, key, open, failed, uploaded } => {
                    if let Some(path) = open {
                        if let Err(e) = open::that_detached(&path) {
                            self.toast_error(trf!("Could not open the file: {e}", "Não foi possível abrir o arquivo: {e}"));
                        }
                    }
                    if let Some(e) = failed {
                        let name = key.rsplit('/').next().unwrap_or(&key).to_string();
                        self.toast_error(trf!("Could not transfer \"{name}\": {e}", "Falha ao transferir \"{name}\": {e}"));
                    }
                    let parent = match key.rfind('/') {
                        Some(i) => &key[..=i],
                        None => "",
                    };
                    if uploaded {
                        self.visited.forget_long();
                    }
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
                            Ok(0) => Ok(tr!("Connected. No buckets yet.", "Conectado. Nenhum bucket ainda.").into()),
                            Ok(1) => Ok(tr!("Connected. 1 bucket found.", "Conectado. 1 bucket encontrado.").into()),
                            Ok(n) => Ok(trf!("Connected. {n} buckets found.", "Conectado. {n} buckets encontrados.")),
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
                            Err(e) => (trf!("Unavailable: {e:#}", "Indisponível: {e:#}"), Vec::new()),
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
                                i.error = Some(trf!("Versions: {e:#}", "Versões: {e:#}"));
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
                            Err(e) => PreviewContent::None(trf!("Could not load: {e:#}", "Não foi possível carregar: {e:#}")),
                            Ok((bytes, total)) => preview_from_bytes(&ctx, &name, bytes, total, counter),
                        };
                        for q in [&mut self.quicklook, &mut self.gallery].into_iter().flatten() {
                            if q.key == key {
                                q.content = content.clone();
                            }
                        }
                    }
                }
                Msg::Picked(then) => {
                    self.picking = false;
                    if let Some(then) = then {
                        then(self);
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
}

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
        if self.show_transfers {
            // Leaves room for some of the file list.
            let max = (ui.available_height() - 140.0).max(140.0);
            egui::Panel::bottom("transfers")
                .resizable(true)
                .default_size(240.0)
                .size_range(140.0..=max)
                .frame(egui::Frame::NONE.fill(p.content).stroke(Stroke::new(1.0, p.separator)))
                .show(ui, |ui| self.transfers_panel(ui));
        }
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
