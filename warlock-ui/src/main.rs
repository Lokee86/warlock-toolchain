use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use std::time::{Duration, SystemTime};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::canvas::Cache;
use iced::{Element, Size, Subscription, Task, Theme, Vector};

mod backend;
mod camera;
mod graph_canvas;
mod layout;
mod model;
mod theme;
mod views;

use crate::backend::{BackendConfig, load_impact, load_workspace, run_sync, snapshot_mtime};
use crate::camera::Camera3D;
use crate::graph_canvas::GraphEvent;
use crate::model::{DisplaySettings, DisplayToggle, ImpactResult, ViewTab, WorkspaceSnapshot};

const VERSION: &str = match option_env!("WARLOCK_UI_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

const USAGE: &str = "\
Warlock Toolchain native GUI (iced)

Usage:
  warlock-ui [--repo <path>] [--bundle <path>]

Options:
  --repo <path>     Repository to inspect (defaults to current working directory)
  --bundle <path>   Resolve Warlock binaries strictly from `<path>/bin` (or WARLOCK_BUNDLE)
  -h, --help        Show this help message
  -V, --version     Print version";

#[derive(Debug, Clone)]
pub enum Message {
    SelectTab(ViewTab),
    SearchChanged(String),
    RefreshRequested,
    SyncRequested,
    ResetViewport,
    WorkspaceLoaded(WorkspaceSnapshot),
    SyncCompleted(Result<WorkspaceSnapshot, String>),
    ImpactLoaded(Result<ImpactResult, String>),
    SelectNodeById(String),
    JumpToPath(String),
    Graph(GraphEvent),
    ToggleDisplay(DisplayToggle),
    SetLanguageFilter(Option<String>),
    SetPitlordFilter(Option<String>),
    SetSymbolFilter(Option<String>),
    ClearFocus,
    FocusNodeIndex(usize),
    FocusTerritory(String),
    ToggleLiveWatch,
    LiveTick,
    Tick,
}

pub struct App {
    pub config: BackendConfig,
    pub active_tab: ViewTab,
    pub snapshot: WorkspaceSnapshot,
    pub selected_node: Option<usize>,
    pub hovered_node: Option<usize>,
    pub impact: ImpactResult,
    pub search_query: String,
    pub camera: Camera3D,
    pub display: DisplaySettings,
    pub anim_time: f32,
    pub live_watch: bool,
    pub last_mtime: Option<SystemTime>,
    pub pitlord_filter: Option<String>,
    pub symbol_filter: Option<String>,
    pub busy: bool,
    pub status_message: String,
    pub graph_cache: Cache,
}

impl App {
    fn boot(config: BackendConfig) -> (Self, Task<Message>) {
        let load_cfg = config.clone();
        let last_mtime = snapshot_mtime(&config.repo);
        let app = Self {
            config,
            active_tab: ViewTab::Graph,
            snapshot: WorkspaceSnapshot::default(),
            selected_node: None,
            hovered_node: None,
            impact: ImpactResult::default(),
            search_query: String::new(),
            camera: Camera3D::default(),
            display: DisplaySettings::default(),
            anim_time: 0.0,
            live_watch: true,
            last_mtime,
            pitlord_filter: None,
            symbol_filter: None,
            busy: true,
            status_message: "Loading repository snapshot...".to_owned(),
            graph_cache: Cache::default(),
        };
        let task = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || load_workspace(&load_cfg))
                    .await
                    .unwrap_or_default()
            },
            Message::WorkspaceLoaded,
        );
        (app, task)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectTab(tab) => {
                self.active_tab = tab;
                Task::none()
            }
            Message::SearchChanged(query) => {
                self.search_query = query;
                self.graph_cache.clear();
                Task::none()
            }
            Message::ResetViewport => {
                self.camera = Camera3D::default();
                self.graph_cache.clear();
                Task::none()
            }
            Message::RefreshRequested => {
                self.busy = true;
                self.status_message = "Refreshing snapshot...".to_owned();
                let cfg = self.config.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || load_workspace(&cfg))
                            .await
                            .unwrap_or_default()
                    },
                    Message::WorkspaceLoaded,
                )
            }
            Message::SyncRequested => {
                self.busy = true;
                self.status_message = "Running Lexicon scan + Arcana sync...".to_owned();
                let cfg = self.config.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || run_sync(&cfg))
                            .await
                            .unwrap_or_else(|e| Err(format!("sync task panicked: {e}")))
                    },
                    Message::SyncCompleted,
                )
            }
            Message::WorkspaceLoaded(snapshot) => {
                self.busy = false;
                self.status_message = format!(
                    "Loaded {} nodes, {} findings",
                    snapshot.graph.nodes.len(),
                    snapshot.findings.len()
                );
                self.snapshot = snapshot;
                self.selected_node = None;
                self.impact = ImpactResult::default();
                self.last_mtime = snapshot_mtime(&self.config.repo);
                self.graph_cache.clear();
                Task::none()
            }
            Message::SyncCompleted(Ok(snapshot)) => {
                self.busy = false;
                self.status_message = "Sync complete".to_owned();
                self.snapshot = snapshot;
                self.selected_node = None;
                self.impact = ImpactResult::default();
                self.last_mtime = snapshot_mtime(&self.config.repo);
                self.graph_cache.clear();
                Task::none()
            }
            Message::SyncCompleted(Err(err)) => {
                self.busy = false;
                self.status_message = format!("Sync failed: {err}");
                Task::none()
            }
            Message::ImpactLoaded(Ok(impact)) => {
                self.impact = impact;
                self.graph_cache.clear();
                Task::none()
            }
            Message::ImpactLoaded(Err(err)) => {
                self.status_message = format!("Impact query: {err}");
                Task::none()
            }
            Message::SelectNodeById(id) => {
                let index = self.snapshot.graph.id_to_index.get(&id).copied();
                self.select_node(index)
            }
            Message::JumpToPath(path) => {
                self.active_tab = ViewTab::Graph;
                let index = self
                    .snapshot
                    .graph
                    .nodes
                    .iter()
                    .position(|node| node.path == path);
                if let Some(idx) = index {
                    let node = &self.snapshot.graph.nodes[idx];
                    self.camera.focus_point(node.x, node.y, node.z);
                }
                self.select_node(index)
            }
            Message::Graph(_)
            | Message::ToggleDisplay(_)
            | Message::SetLanguageFilter(_)
            | Message::SetPitlordFilter(_)
            | Message::SetSymbolFilter(_)
            | Message::ClearFocus
            | Message::FocusNodeIndex(_)
            | Message::FocusTerritory(_)
            | Message::ToggleLiveWatch
            | Message::LiveTick
            | Message::Tick => self.handle_ui_message(message),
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
            Message::SetLanguageFilter(language) => {
                self.display.language_filter = language;
                self.graph_cache.clear();
                Task::none()
            }
            Message::SetPitlordFilter(filter) => {
                self.pitlord_filter = filter;
                Task::none()
            }
            Message::SetSymbolFilter(filter) => {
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
            _ => Task::none(),
        }
    }

    fn focus_node(&mut self, index: usize) -> Task<Message> {
        self.active_tab = ViewTab::Graph;
        if let Some(node) = self.snapshot.graph.nodes.get(index) {
            self.camera.focus_point(node.x, node.y, node.z);
        }
        self.select_node(Some(index))
    }

    fn focus_territory(&mut self, name: &str) -> Task<Message> {
        self.active_tab = ViewTab::Graph;
        if let Some(territory) = self
            .snapshot
            .graph
            .territories
            .iter()
            .find(|t| t.name == name)
        {
            self.camera
                .focus_point(territory.cx, territory.cy, territory.cz);
            self.status_message = format!("Flying to territory `{name}`");
        }
        Task::none()
    }

    /// Check for externally-synced snapshot changes (~every 2 s) and trigger a
    /// background reload when the on-disk snapshot moved forward.
    fn live_tick(&mut self) -> Task<Message> {
        if !self.live_watch || self.busy {
            return Task::none();
        }
        let Some(mtime) = snapshot_mtime(&self.config.repo) else {
            return Task::none();
        };
        if self.last_mtime == Some(mtime) {
            return Task::none();
        }
        if self.last_mtime.is_none() {
            self.last_mtime = Some(mtime);
            return Task::none();
        }
        self.last_mtime = Some(mtime);
        self.busy = true;
        self.status_message = "Live update detected - refreshing snapshot...".to_owned();
        let cfg = self.config.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || load_workspace(&cfg))
                    .await
                    .unwrap_or_default()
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
        };
        *flag = !*flag;
    }

    fn tick(&mut self) -> Task<Message> {
        self.anim_time += 0.033;
        if self.display.auto_rotate {
            self.camera.yaw += 0.004;
        }
        self.camera.step_easing();
        self.graph_cache.clear();
        Task::none()
    }

    fn handle_graph_event(&mut self, event: GraphEvent) -> Task<Message> {
        match event {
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

    fn select_node(&mut self, index: Option<usize>) -> Task<Message> {
        self.selected_node = index;
        self.impact = ImpactResult::default();
        self.graph_cache.clear();
        let Some(node) = index.and_then(|i| self.snapshot.graph.nodes.get(i)) else {
            return Task::none();
        };
        let node_id = node.id.clone();
        let numeric_id = node.node_id;
        let snapshot_dir = self.snapshot.snapshot_dir.clone();
        let cfg = self.config.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    load_impact(&cfg, snapshot_dir.as_deref(), &node_id, numeric_id)
                })
                .await
                .unwrap_or_else(|e| Err(format!("impact task panicked: {e}")))
            },
            Message::ImpactLoaded,
        )
    }

    fn view(&self) -> Element<'_, Message> {
        views::render_app(self)
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = Vec::new();
        if self.live_watch {
            subs.push(iced::time::every(Duration::from_secs(2)).map(|_| Message::LiveTick));
        }
        if self.active_tab == ViewTab::Graph {
            subs.push(keyboard::on_key_press(|key, _modifiers| {
                graph_key_message(&key)
            }));
            let easing = self.camera.goal_target.is_some() || self.camera.goal_distance.is_some();
            if self.display.auto_rotate || easing {
                subs.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::Tick));
            }
        }
        Subscription::batch(subs)
    }

    fn theme(&self) -> Theme {
        theme::warlock_theme()
    }
}

/// Arrow keys orbit the 3D camera; `+`/`-` zoom. Named keys only for orbit so
/// typing in the search box is never hijacked; `+`/`-`/`=`/`_` are also safe
/// because text input on the Graph tab is optional anyway.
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

fn parse_cli() -> Result<Option<BackendConfig>, String> {
    let mut repo: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = env::var_os("WARLOCK_BUNDLE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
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
    Ok(Some(BackendConfig { repo, bundle }))
}

fn main() -> ExitCode {
    let config = match parse_cli() {
        Ok(Some(cfg)) => cfg,
        Ok(None) => return ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("warlock-ui: {msg}");
            return ExitCode::from(2);
        }
    };
    let result = iced::application("Warlock Toolchain", App::update, App::view)
        .subscription(App::subscription)
        .theme(App::theme)
        .window_size(Size::new(1320.0, 840.0))
        .run_with(move || App::boot(config));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("warlock-ui: {err}");
            ExitCode::from(1)
        }
    }
}
