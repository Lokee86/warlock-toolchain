use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use std::time::{Duration, Instant, SystemTime};

use iced::keyboard::{Key, key::Named};
use iced::widget::canvas::Cache;
use iced::{Element, Size, Subscription, Task, Theme, Vector};
use warlock_cli_support::{Output, PrepareExit, Topic, prepare};

mod art;
mod atlas;
mod backend;
mod camera;
mod catalog;
mod explorer;
mod filters;
mod finder;
mod graph_canvas;
mod labels;
mod layout;
mod model;
mod network;
mod regions;
mod shell;
mod source_view;
mod theme;
mod usage;
mod views;

use crate::backend::{
    BackendConfig, load_impact, load_workspace, read_source_preview, run_scan, snapshot_mtime,
};
use crate::camera::Camera3D;
use crate::graph_canvas::GraphEvent;
use crate::model::{
    DisplaySettings, DisplayToggle, ImpactResult, SourceFile, ViewTab, WorkspaceSnapshot,
    shortest_path,
};

const VERSION: &str = match option_env!("WARLOCK_UI_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

const TOPICS: &[Topic] = &[Topic::new(
    "",
    "[--repo <path>] [--bundle <path>]",
    "Open the native desktop map to explore code, dependencies and findings.\n\
     Browsing reads the current snapshot. Choose Initialize & sync or Sync repository\n\
     in the window to update the checkout's Lexicon and Arcana state.",
    "--repo <path>    Checkout to inspect (default: current directory)\n\
     --bundle <path>  Use only <path>/bin for tools (default: WARLOCK_BUNDLE,\n\
                      then sibling executables and PATH if no bundle is set)\n\
     -V, --version    Print the desktop app version",
    "warlock-ui --repo . --bundle ./build",
)];

#[derive(Debug, Clone)]
pub enum Message {
    Explore(explorer::Action),
    ClearFindingScope,
    SelectTab(ViewTab),
    ThemeChanged(theme::Skin),
    Resized(Size),
    ToggleOptions,
    ToggleInspector,
    SourceLoaded(u64, Option<usize>, Result<SourceFile, String>),
    SearchChanged(String),
    RefreshRequested,
    ScanRequested,
    ResetViewport,
    WorkspaceLoaded(WorkspaceSnapshot),
    ScanCompleted(Result<WorkspaceSnapshot, String>),
    ImpactLoaded(u64, Result<ImpactResult, String>),
    SelectNodeById(String),
    JumpToPath(String),
    Graph(GraphEvent),
    ToggleDisplay(DisplayToggle),
    Find(finder::Action),
    SetPitlordFilter(Option<String>),
    SetSymbolFilter(Option<String>),
    MoreSymbols,
    ClearFocus,
    FocusNodeIndex(usize),
    FocusTerritory(String),
    ToggleLiveWatch,
    LiveTick,
    OpenSource {
        path: String,
        line: Option<u64>,
        node: Option<usize>,
    },
    SelectAdr(usize),
    HistoryBack,
    HistoryForward,
    SetPathStart,
    ClearPath,
    Tick,
    SpinnerTick,
}

struct FindingScope {
    name: String,
    indices: std::collections::HashSet<usize>,
}

pub struct App {
    explorer: explorer::State,
    finder: finder::State,
    finding_scope: Option<FindingScope>,
    pub config: BackendConfig,
    pub active_tab: ViewTab,
    pub snapshot: WorkspaceSnapshot,
    pub selected_node: Option<usize>,
    pub hovered_node: Option<usize>,
    pub impact: ImpactResult,
    pub search_query: String,
    pub camera: Camera3D,
    pub display: DisplaySettings,
    pub live_watch: bool,
    pub last_mtime: Option<SystemTime>,
    pub pitlord_filter: Option<String>,
    pub symbol_filter: Option<String>,
    pub symbol_limit: usize,
    pub source: Option<SourceFile>,
    pub source_error: Option<String>,
    pub source_node: Option<usize>,
    pub skin: theme::Skin,
    pub window_size: Size,
    pub show_options: bool,
    pub show_inspector: bool,
    pub impact_pending: bool,
    pub impact_error: Option<String>,
    pub source_pending: bool,
    impact_request: u64,
    source_request: u64,
    queries: [String; 4],
    pub selected_adr: Option<usize>,
    pub history: Vec<usize>,
    pub history_pos: usize,
    pub path_start: Option<usize>,
    pub traced_path: Vec<usize>,
    pub busy: bool,
    pub status_message: String,
    pub graph_cache: Cache,
    pub spinner_frame: usize,
    pub busy_since: Option<Instant>,
}

fn workspace_failure(error: tokio::task::JoinError) -> WorkspaceSnapshot {
    let message = format!("Could not load workspace: {error}");
    WorkspaceSnapshot {
        docs_error: Some(message.clone()),
        findings_error: Some(message.clone()),
        warnings: vec![message],
        ..Default::default()
    }
}

impl App {
    fn boot(config: BackendConfig) -> (Self, Task<Message>) {
        let last_mtime = snapshot_mtime(&config.repo);
        let app = Self {
            explorer: Default::default(),
            finder: Default::default(),
            finding_scope: None,
            config,
            active_tab: ViewTab::Graph,
            snapshot: WorkspaceSnapshot::default(),
            selected_node: None,
            hovered_node: None,
            impact: ImpactResult::default(),
            search_query: String::new(),
            camera: Camera3D::default(),
            display: DisplaySettings::default(),
            live_watch: true,
            last_mtime,
            pitlord_filter: None,
            symbol_filter: None,
            symbol_limit: 200,
            source: None,
            source_error: None,
            source_node: None,
            skin: theme::Skin::default(),
            window_size: Size::new(1320., 840.),
            show_options: false,
            show_inspector: true,
            impact_pending: false,
            impact_error: None,
            source_pending: false,
            impact_request: 0,
            source_request: 0,
            queries: Default::default(),
            selected_adr: None,
            history: Vec::new(),
            history_pos: 0,
            path_start: None,
            traced_path: Vec::new(),
            busy: true,
            status_message: "Loading repository snapshot...".to_owned(),
            graph_cache: Cache::default(),
            spinner_frame: 0,
            busy_since: Some(Instant::now()),
        };
        let task = app.load_task();
        (app, task)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ThemeChanged(_)
            | Message::Resized(_)
            | Message::ToggleOptions
            | Message::ToggleInspector
            | Message::SelectTab(_)
            | Message::SearchChanged(_)
            | Message::ResetViewport => self.update_view(message),
            Message::RefreshRequested | Message::ScanRequested if self.busy => Task::none(),
            Message::RefreshRequested => {
                self.busy = true;
                self.busy_since = Some(Instant::now());
                self.status_message = "Refreshing snapshot...".to_owned();
                self.load_task()
            }
            Message::ScanRequested => {
                self.busy = true;
                self.busy_since = Some(Instant::now());
                let initialize = self.snapshot.needs_init;
                self.status_message = "Updating the Arcana index and graph…".to_owned();
                let cfg = self.config.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || run_scan(&cfg, initialize))
                            .await
                            .unwrap_or_else(|e| Err(format!("scan task panicked: {e}")))
                    },
                    Message::ScanCompleted,
                )
            }
            Message::WorkspaceLoaded(snapshot) | Message::ScanCompleted(Ok(snapshot)) => {
                self.replace_workspace(snapshot);
                Task::none()
            }
            Message::SourceLoaded(id, node, result) => self.finish_source(id, node, result),
            Message::ScanCompleted(Err(err)) => {
                self.busy = false;
                self.busy_since = None;
                self.status_message = format!("Scan failed: {err}");
                Task::none()
            }
            Message::SpinnerTick => {
                self.spinner_frame = self.spinner_frame.wrapping_add(1);
                Task::none()
            }
            Message::ImpactLoaded(id, result) => self.finish_impact(id, result),
            Message::Explore(action) => explorer::update(self, action),
            Message::ClearFindingScope => {
                self.finding_scope = None;
                Task::none()
            }
            Message::SelectNodeById(_)
            | Message::JumpToPath(_)
            | Message::Graph(_)
            | Message::ToggleDisplay(_)
            | Message::Find(_)
            | Message::SetPitlordFilter(_)
            | Message::SetSymbolFilter(_)
            | Message::MoreSymbols
            | Message::ClearFocus
            | Message::FocusNodeIndex(_)
            | Message::FocusTerritory(_)
            | Message::ToggleLiveWatch
            | Message::LiveTick
            | Message::OpenSource { .. }
            | Message::SelectAdr(_)
            | Message::HistoryBack
            | Message::HistoryForward
            | Message::SetPathStart
            | Message::ClearPath
            | Message::Tick => self.handle_ui_message(message),
        }
    }

    fn update_view(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ThemeChanged(skin) => {
                self.skin = skin;
                self.graph_cache.clear();
                Task::none()
            }
            Message::Resized(size) => {
                self.window_size = size;
                Task::none()
            }
            Message::ToggleOptions => {
                self.show_options = !self.show_options;
                Task::none()
            }
            Message::ToggleInspector => {
                self.show_inspector = !self.show_inspector;
                Task::none()
            }
            Message::SelectTab(tab) => {
                self.change_tab(tab);
                Task::none()
            }
            Message::SearchChanged(query) => {
                self.symbol_limit = 200;
                self.search_query = query;
                self.hovered_node = None;
                self.graph_cache.clear();
                Task::none()
            }
            Message::ResetViewport => {
                self.explorer.fit();
                self.camera = Camera3D::default();
                self.graph_cache.clear();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn handle_ui_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Graph(event) => self.handle_graph_event(event),
            Message::ToggleDisplay(toggle) => {
                self.apply_display_toggle(toggle);
                self.graph_cache.clear();
                Task::none()
            }
            Message::Find(action) => finder::update(self, action),
            Message::SetPitlordFilter(filter) => {
                self.pitlord_filter = filter;
                Task::none()
            }
            Message::MoreSymbols => {
                self.symbol_limit += 200;
                Task::none()
            }
            Message::SetSymbolFilter(filter) => {
                self.symbol_limit = 200;
                self.symbol_filter = filter;
                Task::none()
            }
            Message::ClearFocus => self.select_node(None),
            Message::FocusNodeIndex(index) => self.focus_node(index),
            Message::FocusTerritory(name) => self.focus_territory(&name),
            Message::ToggleLiveWatch => {
                self.live_watch = !self.live_watch;
                self.status_message = if self.live_watch {
                    "Live auto-reload enabled".to_owned()
                } else {
                    "Live auto-reload paused".to_owned()
                };
                Task::none()
            }
            Message::LiveTick => self.live_tick(),
            Message::Tick => self.tick(),
            _ => self.handle_nav_message(message),
        }
    }

    fn handle_nav_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectNodeById(id) => {
                let index = self.snapshot.graph.ids.get(&id).copied();
                match index {
                    Some(i) => self.focus_node(i),
                    None => Task::none(),
                }
            }
            Message::JumpToPath(path) => {
                let index = self.snapshot.graph.paths.get(&path).copied();
                if let Some(idx) = index {
                    self.focus_node(idx)
                } else {
                    self.status_message = "File outside the current map".into();
                    Task::none()
                }
            }
            Message::OpenSource { path, line, node } => self.open_source(path, line, node),
            Message::SelectAdr(index) => {
                self.selected_adr = Some(index);
                Task::none()
            }
            Message::HistoryBack => self.history_step(-1),
            Message::HistoryForward => self.history_step(1),
            Message::SetPathStart => {
                self.path_start = self.selected_node;
                self.traced_path.clear();
                self.status_message = match self.path_start {
                    Some(_) => "Path start pinned - select another node to trace the call chain."
                        .to_owned(),
                    None => "Select a node first, then pin it as path start.".to_owned(),
                };
                self.graph_cache.clear();
                Task::none()
            }
            Message::ClearPath => {
                self.path_start = None;
                self.traced_path.clear();
                self.graph_cache.clear();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn finish_impact(&mut self, id: u64, result: Result<ImpactResult, String>) -> Task<Message> {
        if id == self.impact_request {
            self.impact_pending = false;
            match result {
                Ok(impact) => self.impact = impact,
                Err(e) => self.impact_error = Some(e),
            }
            self.graph_cache.clear();
        }
        Task::none()
    }

    fn finish_source(
        &mut self,
        id: u64,
        node: Option<usize>,
        result: Result<SourceFile, String>,
    ) -> Task<Message> {
        if id != self.source_request {
            return Task::none();
        }
        self.source_pending = false;
        match result {
            Ok(file) => {
                let jump = source_view::scroll_to_focus(&file);
                self.source = Some(file);
                self.source_node = node;
                jump
            }
            Err(err) => {
                self.source_error = Some(err);
                Task::none()
            }
        }
    }

    fn open_source(
        &mut self,
        path: String,
        line: Option<u64>,
        node: Option<usize>,
    ) -> Task<Message> {
        self.change_tab(ViewTab::Source);
        self.source = None;
        self.source_node = None;
        self.source_pending = true;
        self.source_error = None;
        self.source_request += 1;
        let id = self.source_request;
        let repo = self.config.repo.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || read_source_preview(&repo, &path, line))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
            },
            move |result| Message::SourceLoaded(id, node, result),
        )
    }

    fn change_tab(&mut self, tab: ViewTab) {
        fn slot(tab: ViewTab) -> usize {
            match tab {
                ViewTab::Symbols => 1,
                ViewTab::Pitlord => 2,
                ViewTab::Archivist => 3,
                _ => 0,
            }
        }
        self.queries[slot(self.active_tab)] = std::mem::take(&mut self.search_query);
        self.search_query = std::mem::take(&mut self.queries[slot(tab)]);
        self.finder.dismiss();
        self.active_tab = tab;
        self.hovered_node = None;
        self.graph_cache.clear();
    }

    /// True while any background work is running so views can show a live
    /// processing indicator on every tab.
    pub fn is_processing(&self) -> bool {
        self.busy || self.impact_pending || self.source_pending || self.explorer.is_pending()
    }

    /// Current braille spinner glyph, advanced by `Message::SpinnerTick`.
    pub fn spinner_glyph(&self) -> &'static str {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        FRAMES[self.spinner_frame % FRAMES.len()]
    }

    /// ` (N.Ns)` suffix for the current workspace-wide busy duration.
    pub fn busy_elapsed_suffix(&self) -> String {
        match self.busy_since {
            Some(since) => format!(" ({:.1}s)", since.elapsed().as_secs_f32()),
            None => String::new(),
        }
    }

    fn replace_workspace(&mut self, snapshot: WorkspaceSnapshot) {
        self.busy = false;
        self.busy_since = None;
        self.status_message = if snapshot.warnings.is_empty() {
            if snapshot.publication.is_some() {
                "Snapshot ready"
            } else {
                "No snapshot"
            }
        } else {
            "Check workspace status"
        }
        .to_owned();
        self.explorer.reset(&snapshot);
        self.finder = finder::State::new(&snapshot.graph);
        self.finding_scope = None;
        self.snapshot = snapshot;
        self.selected_node = None;
        self.hovered_node = None;
        self.impact = ImpactResult::default();
        self.impact_pending = false;
        self.impact_error = None;
        self.impact_request += 1;
        self.history.clear();
        self.history_pos = 0;
        self.path_start = None;
        self.traced_path.clear();
        self.source = None;
        self.source_error = None;
        self.source_node = None;
        self.source_pending = false;
        self.source_request += 1;
        self.selected_adr = (!self.snapshot.adrs.is_empty()).then_some(0);
        self.symbol_filter = None;
        self.symbol_limit = 200;
        self.camera = Camera3D::default();
        self.last_mtime = self.snapshot.observed_mtime;
        self.graph_cache.clear();
    }

    fn history_step(&mut self, direction: i32) -> Task<Message> {
        let next = self.history_pos as i32 + direction;
        if next < 0 || next as usize >= self.history.len() {
            return Task::none();
        }
        self.history_pos = next as usize;
        let index = self.history[self.history_pos];
        self.reveal_node(index);
        self.select_node(Some(index))
    }

    fn reveal_node(&mut self, index: usize) {
        if !self.finder.filters.allows(index) {
            let _ = finder::update(self, finder::Action::Filter(filters::Change::Reset));
        }
        if let Some(node) = self.snapshot.graph.nodes.get(index) {
            self.camera.focus_point(node.x, node.y, node.z);
        }
    }

    fn focus_node(&mut self, index: usize) -> Task<Message> {
        self.change_tab(ViewTab::Graph);
        self.explorer.constellation();
        self.search_query.clear();
        self.reveal_node(index);
        self.select_node(Some(index))
    }

    fn focus_territory(&mut self, name: &str) -> Task<Message> {
        self.change_tab(ViewTab::Graph);
        self.explorer.constellation();
        self.finder.clear_pin();
        self.search_query.clear();
        if let Some(i) = self
            .snapshot
            .graph
            .territories
            .iter()
            .position(|t| t.name == name)
        {
            if self
                .finder
                .filters
                .members(&self.snapshot.graph, i)
                .is_empty()
            {
                let _ = finder::update(self, finder::Action::Filter(filters::Change::Reset));
            }
            let territory = &self.snapshot.graph.territories[i];
            self.camera
                .focus_point(territory.cx, territory.cy, territory.cz);
            self.camera.goal_distance = Some((territory.radius * 2.6).clamp(10., 540.));
            self.graph_cache.clear();
            self.status_message = format!("Territory · {name}");
        }
        Task::none()
    }

    /// Check for external Arcana publications (~every 2 s) and trigger a
    /// background reload when the on-disk snapshot moved forward.
    fn live_tick(&mut self) -> Task<Message> {
        if !self.live_watch || self.busy {
            return Task::none();
        }
        let mtime = snapshot_mtime(&self.config.repo);
        if self.last_mtime == mtime {
            return Task::none();
        }

        self.last_mtime = mtime;
        self.busy = true;
        self.busy_since = Some(Instant::now());
        self.status_message = "Live update detected - refreshing snapshot...".to_owned();
        self.load_task()
    }

    fn load_task(&self) -> Task<Message> {
        let cfg = self.config.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || load_workspace(&cfg))
                    .await
                    .unwrap_or_else(workspace_failure)
            },
            Message::WorkspaceLoaded,
        )
    }

    fn apply_display_toggle(&mut self, toggle: DisplayToggle) {
        let flag = match toggle {
            DisplayToggle::Orbit => &mut self.display.auto_rotate,
            DisplayToggle::Bloom => &mut self.display.show_bloom,
            DisplayToggle::Territories => &mut self.display.show_territories,
            DisplayToggle::Edges => &mut self.display.show_edges,
            DisplayToggle::Labels => &mut self.display.show_labels,
            DisplayToggle::Isolate => &mut self.display.isolate_neighborhood,
        };
        *flag = !*flag;
    }

    fn tick(&mut self) -> Task<Message> {
        if self.display.auto_rotate {
            self.camera.yaw += 0.004;
        }
        self.camera.step_easing();
        self.graph_cache.clear();
        Task::none()
    }

    fn handle_graph_event(&mut self, event: GraphEvent) -> Task<Message> {
        match event {
            GraphEvent::SelectRegion(index) => {
                explorer::update(self, explorer::Action::Select(index))
            }
            GraphEvent::HoverRegion(index) => {
                self.explorer.hovered = index;
                self.graph_cache.clear();
                Task::none()
            }
            GraphEvent::SelectNode(index) => self.select_node(index),
            GraphEvent::HoverNode(index) => {
                self.hovered_node = index;
                self.graph_cache.clear();
                Task::none()
            }
            GraphEvent::Orbit(delta) => {
                self.camera.orbit(delta.x, delta.y);
                self.graph_cache.clear();
                Task::none()
            }
            GraphEvent::Pan(delta) => {
                self.camera.pan(delta.x, delta.y);
                self.graph_cache.clear();
                Task::none()
            }
            GraphEvent::Zoom(factor) => {
                self.camera.zoom(factor);
                self.graph_cache.clear();
                Task::none()
            }
        }
    }

    fn push_history(&mut self, index: usize) {
        if self.history.is_empty() {
            self.history.push(index);
            self.history_pos = 0;
            return;
        }
        self.history.truncate(self.history_pos + 1);
        self.history.push(index);
        self.history_pos = self.history.len() - 1;
    }

    fn update_traced_path(&mut self, index: usize) {
        let Some(start) = self.path_start else {
            return;
        };
        self.traced_path = if start == index {
            Vec::new()
        } else {
            shortest_path(&self.snapshot.graph, start, index).unwrap_or_default()
        };
    }

    fn select_node(&mut self, index: Option<usize>) -> Task<Message> {
        self.finder.clear_pin();
        self.impact_request += 1;
        self.hovered_node = None;
        self.impact_pending = false;
        self.impact_error = None;
        self.traced_path.clear();
        let index = index.filter(|&i| i < self.snapshot.graph.nodes.len());
        self.selected_node = index;
        if index.is_some() {
            self.explorer.expanded = false;
            self.show_inspector = true;
        }
        if let Some(i) = index
            && self.history.get(self.history_pos) != Some(&i)
        {
            self.push_history(i);
        }
        if let Some(i) = index {
            self.update_traced_path(i);
        }
        self.impact = ImpactResult::default();
        self.graph_cache.clear();
        let Some(node) = index.and_then(|i| self.snapshot.graph.nodes.get(i)) else {
            return Task::none();
        };
        self.impact_pending = true;
        let request_id = self.impact_request;
        let node_id = node.id.clone();
        let numeric_id = node.node_id;
        let publication = self.snapshot.publication.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    load_impact(publication.as_deref(), &node_id, numeric_id)
                })
                .await
                .unwrap_or_else(|e| Err(format!("impact task panicked: {e}")))
            },
            move |result| Message::ImpactLoaded(request_id, result),
        )
    }

    fn view(&self) -> Element<'_, Message> {
        views::render_app(self)
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![iced::window::resize_events().map(|(_, s)| Message::Resized(s))];
        if self.live_watch {
            subs.push(iced::time::every(Duration::from_secs(2)).map(|_| Message::LiveTick));
        }
        if self.is_processing() {
            subs.push(iced::time::every(Duration::from_millis(120)).map(|_| Message::SpinnerTick));
        }
        if self.active_tab == ViewTab::Graph {
            subs.push(finder::keys(self.finder.searching()));
            let easing = self.camera.goal_target.is_some() || self.camera.goal_distance.is_some();
            if self.display.auto_rotate || easing {
                subs.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::Tick));
            }
        }
        Subscription::batch(subs)
    }

    fn theme(&self) -> Theme {
        self.skin.theme()
    }
}

/// Camera shortcuts only receive keys left unhandled on the graph.
fn graph_key_message(key: &Key) -> Option<Message> {
    let event = match key {
        Key::Named(Named::ArrowLeft) => GraphEvent::Orbit(Vector::new(-14.0, 0.0)),
        Key::Named(Named::ArrowRight) => GraphEvent::Orbit(Vector::new(14.0, 0.0)),
        Key::Named(Named::ArrowUp) => GraphEvent::Orbit(Vector::new(0.0, -9.0)),
        Key::Named(Named::ArrowDown) => GraphEvent::Orbit(Vector::new(0.0, 9.0)),
        Key::Character(c) if c.as_str() == "+" || c.as_str() == "=" => GraphEvent::Zoom(1.1),
        Key::Character(c) if c.as_str() == "-" || c.as_str() == "_" => GraphEvent::Zoom(1.0 / 1.1),
        _ => return None,
    };
    Some(Message::Graph(event))
}

fn parse_cli(
    mut args: impl Iterator<Item = OsString>,
    output: Output,
) -> Result<Option<BackendConfig>, String> {
    let mut repo: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = env::var_os("WARLOCK_BUNDLE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "-V" | "--version" => {
                println!("warlock-ui {VERSION}");
                return Ok(None);
            }
            "--repo" => {
                let value = args.next().ok_or("missing value for `--repo`")?;
                repo = Some(PathBuf::from(value));
            }
            "--bundle" => {
                let value = args.next().ok_or("missing value for `--bundle`")?;
                bundle = Some(PathBuf::from(value));
            }
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    let repo = match repo {
        Some(path) => path,
        None => env::current_dir().map_err(|e| format!("failed to read current dir: {e}"))?,
    };
    Ok(Some(BackendConfig {
        repo,
        bundle,
        output,
    }))
}

fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let invocation = match prepare(
        "warlock-ui",
        args,
        TOPICS,
        &["--repo", "--bundle"],
        &[],
        |_| false,
    ) {
        Ok(invocation) => invocation,
        Err(PrepareExit::Help) => return ExitCode::SUCCESS,
        Err(PrepareExit::UnknownTopic {
            message,
            json_diagnostics: _,
        }) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let output = invocation.output;
    let config = match parse_cli(invocation.args.into_iter(), output.clone()) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => return ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("warlock-ui: {msg}");
            return ExitCode::from(2);
        }
    };
    output.verbose("Opening the desktop map");
    output.detail(format_args!(
        "Tool lookup uses {}",
        if config.bundle.is_some() {
            "the selected bundle only"
        } else {
            "sibling executables, then PATH"
        }
    ));
    let result = iced::application(move || App::boot(config.clone()), App::update, App::view)
        .title("Warlock Toolchain")
        .antialiasing(true)
        .subscription(App::subscription)
        .theme(App::theme)
        .font(include_bytes!("../assets/Cinzel.ttf").as_slice())
        .window(iced::window::Settings {
            size: Size::new(1320., 840.),
            min_size: Some(Size::new(850., 620.)),
            ..Default::default()
        })
        .run();
    output.finish(result.is_ok());
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("warlock-ui: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::boot(BackendConfig {
            repo: PathBuf::new(),
            bundle: None,
            output: Output::default(),
        })
        .0
    }

    #[test]
    fn spinner_tick_advances_glyph_and_busy_transitions_track_elapsed() {
        let mut app = app();
        // Boot starts busy so the workspace load shows a live indicator.
        assert!(app.busy);
        assert!(app.busy_since.is_some());
        assert!(app.is_processing());
        assert!(!app.busy_elapsed_suffix().is_empty());

        let frame = app.spinner_frame;
        let glyph = app.spinner_glyph();
        let _ = app.update(Message::SpinnerTick);
        assert_eq!(app.spinner_frame, frame.wrapping_add(1));
        assert_ne!(app.spinner_glyph(), glyph);
        for _ in 0..9 {
            let _ = app.update(Message::SpinnerTick);
        }
        assert_eq!(app.spinner_glyph(), glyph);

        app.replace_workspace(WorkspaceSnapshot::default());
        assert!(!app.busy);
        assert!(app.busy_since.is_none());
        assert_eq!(app.busy_elapsed_suffix(), "");
        assert!(!app.is_processing());

        let _ = app.update(Message::RefreshRequested);
        assert!(app.busy);
        assert!(app.busy_since.is_some());
        assert!(app.is_processing());

        let _ = app.update(Message::ScanCompleted(Err("boom".to_owned())));
        assert!(!app.busy);
        assert!(app.busy_since.is_none());
        assert!(!app.is_processing());
    }

    #[test]
    fn pending_impact_and_source_reads_count_as_processing() {
        let mut app = app();
        app.replace_workspace(WorkspaceSnapshot::default());
        assert!(!app.is_processing());
        app.impact_pending = true;
        assert!(app.is_processing());
        app.impact_pending = false;
        app.source_pending = true;
        assert!(app.is_processing());
        app.source_pending = false;
        assert!(!app.is_processing());
    }

    #[test]
    fn searches_are_independent_and_themes_preserve_navigation() {
        let mut app = app();
        let _ = app.update(Message::SearchChanged("render".into()));
        app.change_tab(ViewTab::Pitlord);
        assert!(app.search_query.is_empty());
        let _ = app.update(Message::SearchChanged("complexity".into()));
        let _ = app.update(Message::ThemeChanged(theme::Skin::Parchment));
        assert_eq!(app.active_tab, ViewTab::Pitlord);
        assert_eq!(app.search_query, "complexity");
        app.change_tab(ViewTab::Graph);
        assert_eq!(app.search_query, "render");
        assert_eq!(app.skin, theme::Skin::Parchment);
    }

    #[test]
    fn reload_invalidates_history_and_late_source_and_impact_results() {
        let mut app = app();
        app.snapshot.graph = model::test_graph(&serde_json::json!({
            "nodes": [{"node_id": 1, "path": "a.rs"}]
        }));
        let _ = app.select_node(Some(0));
        let _ = app.open_source("a.rs".into(), Some(1), Some(0));
        let (impact, source) = (app.impact_request, app.source_request);
        assert!(app.impact_pending && app.source_pending);
        assert_eq!(app.history, [0]);
        app.replace_workspace(WorkspaceSnapshot::default());
        let _ = app.update(Message::ImpactLoaded(impact, Err("late impact".into())));
        let _ = app.update(Message::SourceLoaded(
            source,
            Some(0),
            Err("late read".into()),
        ));
        assert!(app.history.is_empty() && app.selected_node.is_none());
        assert!(!app.impact_pending && !app.source_pending);
        assert!(app.impact_error.is_none() && app.source_error.is_none());
    }
    #[test]
    fn regional_selection_zoom_and_fit_keep_the_target_and_reset_group_ids() {
        use explorer::{Action, Mode};
        let mut app = app();
        let graph = model::test_graph(&serde_json::json!({
            "nodes":[{"node_id":1,"name":"run","kind":"function","path":"lib/api.rs"},
                {"node_id":2,"name":"start","kind":"function","path":"bin/main.rs"},
                {"node_id":3,"name":"other","kind":"function","path":"tests/example.rs"}],
            "edges":[{"source_node_id":2,"target_node_id":1,"relation":"calls"}]
        }));
        app.replace_workspace(WorkspaceSnapshot {
            graph,
            ..Default::default()
        });
        let _ = app.update(Message::Explore(Action::Expand));
        let _ = app.update(Message::Graph(GraphEvent::SelectRegion(Some(0))));
        assert!(!app.explorer.expanded);
        assert!(app.selected_node.is_none());
        let _ = app.update(Message::Explore(Action::Mode(Mode::Effects)));
        assert_eq!(app.explorer.layer().unwrap().selected, Some(0));
        let _ = app.update(Message::Explore(Action::Choose(0)));
        let _ = app.update(Message::Explore(Action::Evidence(
            2,
            Ok(Default::default()),
        )));
        assert!(app.explorer.layer().unwrap().regional);
        let _ = app.update(Message::Graph(GraphEvent::SelectRegion(Some(1))));
        let _ = app.update(Message::Explore(Action::Focus));
        assert!(!app.explorer.layer().unwrap().regional);
        assert!(app.camera.goal_target.is_some());
        // A region index is not an effect-group index, even after zooming.
        let _ = app.update(Message::Explore(Action::Mode(Mode::Architecture)));
        let _ = app.update(Message::Graph(GraphEvent::SelectRegion(Some(2))));
        assert_eq!(app.explorer.layer().unwrap().selected, Some(2));
        let _ = app.update(Message::Graph(GraphEvent::SelectRegion(None)));
        let _ = app.update(Message::Explore(Action::Mode(Mode::Effects)));
        let _ = app.update(Message::ResetViewport);
        let layer = app.explorer.layer().unwrap();
        assert!(layer.regional && layer.selected.is_none());
        assert_eq!(layer.network.blocks[0].members, vec![0]);
        assert!(app.camera.goal_target.is_none());
    }

    fn search_app() -> App {
        let mut app = app();
        let graph = model::test_graph(&serde_json::json!({"nodes":[
            {"node_id":0,"name":"api","kind":"function","path":"lib/api.rs"},
            {"node_id":1,"name":"call","kind":"method","path":"client/lib.rs"},
            {"node_id":2,"name":"entry","kind":"function","path":"app/main.rs"}],
            "edges":[{"source_node_id":1,"target_node_id":0,"relation":"calls"},
                {"source_node_id":2,"target_node_id":1,"relation":"calls"}]
        }));
        app.replace_workspace(WorkspaceSnapshot {
            graph,
            ..Default::default()
        });
        app
    }

    #[test]
    fn finding_zoom_preserves_modes_selection_expansion_and_pending_scenario() {
        use explorer::{Action, Mode};
        use finder::Action as Find;
        let mut app = search_app();
        let _ = app.select_node(Some(2));
        for (mode, name, i) in [
            (Mode::Architecture, "call", 1),
            (Mode::Constellation, "api", 0),
            (Mode::Effects, "entry", 2),
        ] {
            if mode == Mode::Effects {
                let _ = app.update(Message::Explore(Action::Choose(0)));
            }
            let _ = app.update(Message::Explore(Action::Mode(mode)));
            app.explorer.expanded = true;
            app.camera = Camera3D::default();
            let _ = app.update(Message::Find(Find::Query(name.into())));
            assert!(app.camera.goal_target.is_none());
            assert!(!app.finder.filters.active());
            let _ = app.update(Message::Find(Find::Pick(0)));
            if mode == Mode::Effects {
                let _ = app.update(Message::Explore(Action::Evidence(
                    2,
                    Ok(Default::default()),
                )));
                let layer = app.explorer.layer().unwrap();
                assert!(layer.impact && layer.regional);
                assert_eq!(layer.network.blocks[0].members, [0]);
                assert_eq!(app.explorer.effect_at(i), Some("Downstream caller"));
            }
            let node = &app.snapshot.graph.nodes[i];
            assert_eq!(app.camera.goal_target, Some([node.x, node.y, node.z]));
            assert!(app.camera.goal_distance.unwrap() < app.camera.distance);
            assert_eq!(app.explorer.mode, mode);
            assert!(app.explorer.expanded);
            assert_eq!(app.selected_node, Some(2));
            assert_eq!(app.finder.located(), Some(i));
        }
        app.replace_workspace(WorkspaceSnapshot::default());
        assert_eq!(app.finder.located(), None);
    }

    #[test]
    fn filters_rebuild_region_links_and_keep_the_complete_blast_radius() {
        use finder::Action as Find;
        let mut app = search_app();
        let filter = |change| Message::Find(Find::Filter(change));
        let _ = app.update(Message::Graph(GraphEvent::SelectRegion(Some(1))));
        let _ = app.update(filter(filters::Change::Kind(Some("function".into()))));
        let layer = app.explorer.layer().unwrap();
        assert!(layer.selected.is_none());
        assert_eq!(layer.network.blocks.len(), 2);
        assert!(layer.network.links.is_empty());
        let _ = app.update(Message::Explore(explorer::Action::Choose(0)));
        let _ = app.update(Message::Explore(explorer::Action::Evidence(
            2,
            Ok(Default::default()),
        )));
        let layer = app.explorer.layer().unwrap();
        assert_eq!(layer.network.blocks.len(), 2);
        assert_eq!(layer.network.blocks[1].level, 2);
        assert!(layer.network.links.is_empty());
        assert_eq!(app.explorer.effect_at(1), Some("Review call site"));
        let _ = app.update(filter(filters::Change::Reset));
        let layer = app.explorer.layer().unwrap();
        assert_eq!(layer.network.links.len(), 2);
        let _ = app.update(filter(filters::Change::Region(Some("client".into()))));
        let _ = app.update(Message::Find(Find::Query("entry".into())));
        let _ = app.update(Message::Find(Find::Pick(0)));
        assert_eq!(app.finder.located(), Some(2));
        assert!(!app.finder.filters.allows(2));
        let _ = app.update(Message::Find(Find::Clear));
        assert!(!app.finder.filters.allows(2));
        app.replace_workspace(WorkspaceSnapshot::default());
        assert!(!app.finder.filters.active());
    }
}
