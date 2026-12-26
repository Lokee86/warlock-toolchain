use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use iced::widget::canvas::Cache;
use iced::{Element, Size, Task, Theme, Vector};

mod backend;
mod graph_canvas;
mod layout;
mod model;
mod theme;
mod views;

use crate::backend::{BackendConfig, load_impact, load_workspace, run_sync};
use crate::graph_canvas::GraphEvent;
use crate::model::{ImpactResult, ViewTab, WorkspaceSnapshot};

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
}

pub struct App {
    pub config: BackendConfig,
    pub active_tab: ViewTab,
    pub snapshot: WorkspaceSnapshot,
    pub selected_node: Option<usize>,
    pub hovered_node: Option<usize>,
    pub impact: ImpactResult,
    pub search_query: String,
    pub pan: Vector,
    pub zoom: f32,
    pub busy: bool,
    pub status_message: String,
    pub graph_cache: Cache,
}

impl App {
    fn boot(config: BackendConfig) -> (Self, Task<Message>) {
        let load_cfg = config.clone();
        let app = Self {
            config,
            active_tab: ViewTab::Graph,
            snapshot: WorkspaceSnapshot::default(),
            selected_node: None,
            hovered_node: None,
            impact: ImpactResult::default(),
            search_query: String::new(),
            pan: Vector::new(0.0, 0.0),
            zoom: 1.0,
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
                self.pan = Vector::new(0.0, 0.0);
                self.zoom = 1.0;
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
                self.graph_cache.clear();
                Task::none()
            }
            Message::SyncCompleted(Ok(snapshot)) => {
                self.busy = false;
                self.status_message = "Sync complete".to_owned();
                self.snapshot = snapshot;
                self.selected_node = None;
                self.impact = ImpactResult::default();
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
                    self.pan = Vector::new(-node.x, -node.y);
                }
                self.select_node(index)
            }
            Message::Graph(event) => self.handle_graph_event(event),
        }
    }

    fn handle_graph_event(&mut self, event: GraphEvent) -> Task<Message> {
        match event {
            GraphEvent::SelectNode(index) => self.select_node(index),
            GraphEvent::HoverNode(index) => {
                self.hovered_node = index;
                self.graph_cache.clear();
                Task::none()
            }
            GraphEvent::Pan(delta) => {
                self.pan = Vector::new(self.pan.x + delta.x, self.pan.y + delta.y);
                self.graph_cache.clear();
                Task::none()
            }
            GraphEvent::Zoom { factor, cursor: _ } => {
                self.zoom = (self.zoom * factor).clamp(0.2, 4.5);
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

    fn theme(&self) -> Theme {
        theme::warlock_theme()
    }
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
