use std::collections::HashSet;

use iced::border::Radius;
use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Theme, Vector};

use crate::camera::{Camera3D, ProjectedPoint};
use crate::model::{DisplaySettings, GraphData, GraphNode};
use crate::theme::{
    ACCENT, ACCENT_LIGHT, BG_CANVAS, BG_RAIL, SEVERITY_WARN, STATUS_OK, TEXT_MUTED, TEXT_PRIMARY,
    language_color,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GraphEvent {
    SelectNode(Option<usize>),
    HoverNode(Option<usize>),
    Orbit(Vector),
    Pan(Vector),
    Zoom(f32),
}

pub struct GraphCanvas<'a> {
    pub graph: &'a GraphData,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub impacted: &'a HashSet<String>,
    pub traced: &'a [usize],
    pub search_query: &'a str,
    pub camera: &'a Camera3D,
    pub display: &'a DisplaySettings,
    pub anim_time: f32,
    pub cache: &'a canvas::Cache,
}

impl canvas::Program<GraphEvent> for GraphCanvas<'_> {
    type State = CanvasInteraction;

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            let bounds = Rectangle::new(Point::ORIGIN, bounds.size());
            frame.fill_rectangle(bounds.position(), bounds.size(), BG_CANVAS);
            if self.graph.nodes.is_empty() {
                draw_empty_hint(frame, bounds);
                return;
            }
            draw_motes(frame, self, bounds);
            draw_astrolabe(frame, self, bounds);
            draw_territories(frame, self, bounds);
            draw_edges(frame, self, bounds);
            draw_ley_pulses(frame, self, bounds);
            draw_nodes(frame, self, bounds);
            draw_tooltip(frame, self, bounds);
            draw_hud_hint(frame, bounds);
        });
        vec![geometry]
    }

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<GraphEvent>) {
        let Some(cursor_position) = cursor.position_in(bounds) else {
            state.drag_button = None;
            return (canvas::event::Status::Ignored, None);
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                button_pressed(state, button, cursor_position)
            }
            Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                self.button_released(state, button, cursor_position, bounds)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                self.cursor_moved(state, cursor_position, bounds)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => wheel_scrolled(delta),
            _ => (canvas::event::Status::Ignored, None),
        }
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag_button.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

fn button_pressed(
    state: &mut CanvasInteraction,
    button: mouse::Button,
    cursor: Point,
) -> (canvas::event::Status, Option<GraphEvent>) {
    if matches!(
        button,
        mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle
    ) {
        state.drag_button = Some(button);
        state.drag_moved = false;
        state.last_cursor = Some(cursor);
        return (canvas::event::Status::Captured, None);
    }
    (canvas::event::Status::Ignored, None)
}

fn wheel_scrolled(delta: mouse::ScrollDelta) -> (canvas::event::Status, Option<GraphEvent>) {
    let scroll = match delta {
        mouse::ScrollDelta::Lines { y, .. } => y,
        mouse::ScrollDelta::Pixels { y, .. } => y / 60.0,
    };
    let factor = if scroll > 0.0 { 1.12 } else { 1.0 / 1.12 };
    (
        canvas::event::Status::Captured,
        Some(GraphEvent::Zoom(factor)),
    )
}

impl GraphCanvas<'_> {
    fn button_released(
        &self,
        state: &mut CanvasInteraction,
        button: mouse::Button,
        cursor: Point,
        bounds: Rectangle,
    ) -> (canvas::event::Status, Option<GraphEvent>) {
        if state.drag_button != Some(button) {
            return (canvas::event::Status::Captured, None);
        }
        state.drag_button = None;
        if !state.drag_moved && button == mouse::Button::Left {
            return (
                canvas::event::Status::Captured,
                Some(GraphEvent::SelectNode(self.hit_test(cursor, bounds))),
            );
        }
        (canvas::event::Status::Captured, None)
    }

    fn cursor_moved(
        &self,
        state: &mut CanvasInteraction,
        cursor: Point,
        bounds: Rectangle,
    ) -> (canvas::event::Status, Option<GraphEvent>) {
        if let Some(button) = state.drag_button {
            let last = state.last_cursor.unwrap_or(cursor);
            let delta = Vector::new(cursor.x - last.x, cursor.y - last.y);
            if delta.x.abs() + delta.y.abs() > 1.5 {
                state.drag_moved = true;
            }
            state.last_cursor = Some(cursor);
            let event = if button == mouse::Button::Left {
                GraphEvent::Orbit(delta)
            } else {
                GraphEvent::Pan(delta)
            };
            return (canvas::event::Status::Captured, Some(event));
        }
        let hovered = self.hit_test(cursor, bounds);
        if hovered != self.hovered {
            return (
                canvas::event::Status::Ignored,
                Some(GraphEvent::HoverNode(hovered)),
            );
        }
        (canvas::event::Status::Ignored, None)
    }
}

#[derive(Default)]
pub struct CanvasInteraction {
    drag_button: Option<mouse::Button>,
    drag_moved: bool,
    last_cursor: Option<Point>,
}

impl GraphCanvas<'_> {
    /// Neighborhood isolation: when enabled and a node is selected, only the
    /// selected node, its direct neighbors, impacted nodes, and any traced
    /// path remain fully visible.
    fn isolated_set(&self) -> Option<HashSet<usize>> {
        if !self.display.isolate_neighborhood {
            return None;
        }
        let selected = self.selected?;
        let mut set: HashSet<usize> = [selected].into_iter().collect();
        for edge in &self.graph.edges {
            if edge.source == selected {
                set.insert(edge.target);
            }
            if edge.target == selected {
                set.insert(edge.source);
            }
        }
        for (index, node) in self.graph.nodes.iter().enumerate() {
            if self.impacted.contains(&node.id) {
                set.insert(index);
            }
        }
        set.extend(self.traced.iter().copied());
        Some(set)
    }

    fn traced_node(&self, index: usize) -> bool {
        self.traced.contains(&index)
    }

    fn traced_edge(&self, a: usize, b: usize) -> bool {
        self.traced.windows(2).any(|w| w[0] == a && w[1] == b)
    }

    fn project(&self, node: &GraphNode, bounds: Rectangle) -> Option<ProjectedPoint> {
        self.camera.project(node.x, node.y, node.z, bounds)
    }

    fn project_nodes(&self, bounds: Rectangle) -> Vec<(usize, ProjectedPoint)> {
        self.graph
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| self.project(node, bounds).map(|p| (index, p)))
            .collect()
    }

    /// Nearest projected node to `cursor`, preferring the front-most hits.
    fn hit_test(&self, cursor: Point, bounds: Rectangle) -> Option<usize> {
        let mut best: Option<(usize, f32, f32)> = None; // (index, dist_px, depth)
        for (index, proj) in self.project_nodes(bounds) {
            let dx = proj.screen.x - cursor.x;
            let dy = proj.screen.y - cursor.y;
            let dist = (dx * dx + dy * dy).sqrt();
            let node = &self.graph.nodes[index];
            let radius = node_radius(node, proj.scale) + 5.0;
            if dist > radius.max(10.0) {
                continue;
            }
            let better = best
                .map(|(_, d, depth)| depth > proj.depth || (depth == proj.depth && dist < d))
                .unwrap_or(true);
            if better {
                best = Some((index, dist, proj.depth));
            }
        }
        best.map(|(index, _, _)| index)
    }
}

fn node_radius(node: &GraphNode, scale: f32) -> f32 {
    ((4.0 + (node.degree.min(8) as f32) * 0.8) * scale).clamp(2.0, 26.0)
}

fn node_matches(node: &GraphNode, query: &str) -> bool {
    query.is_empty()
        || node.name.to_lowercase().contains(query)
        || node.path.to_lowercase().contains(query)
}

fn node_color(node: &GraphNode, selected: bool, impacted: bool) -> Color {
    if selected {
        ACCENT_LIGHT
    } else if impacted {
        SEVERITY_WARN
    } else {
        language_color(&node.language)
    }
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

/// Deterministic low-alpha background motes in 3D space — they parallax with
/// the camera to make orbit/zoom depth legible.
fn draw_motes(frame: &mut Frame, canvas: &GraphCanvas<'_>, bounds: Rectangle) {
    for i in 0..45usize {
        let angle = i as f32 * 2.399_963;
        let band = (i * 7 % 5) as f32;
        let y = ((i * 31 % 97) as f32 - 48.0) * 6.0;
        let r = 300.0 + band * 120.0;
        let Some(proj) = canvas
            .camera
            .project(r * angle.cos(), y, r * angle.sin(), bounds)
        else {
            continue;
        };
        let radius = 1.2 + ((i * 13) % 3) as f32;
        frame.fill(
            &Path::circle(proj.screen, radius),
            with_alpha(ACCENT_LIGHT, 0.04 + band * 0.018),
        );
    }
}

/// Two faint perspective-projected equatorial rings with cardinal ticks — a
/// Warlock astrolabe that makes 3D orbit rotation readable.
fn draw_astrolabe(frame: &mut Frame, canvas: &GraphCanvas<'_>, bounds: Rectangle) {
    let ring_color = with_alpha(ACCENT, 0.09);
    let tick_color = with_alpha(ACCENT, 0.18);
    for radius in [220.0f32, 380.0] {
        let mut prev: Option<Point> = None;
        for i in 0..=48usize {
            let angle = i as f32 / 48.0 * std::f32::consts::TAU;
            let point = canvas
                .camera
                .project(radius * angle.cos(), 0.0, radius * angle.sin(), bounds)
                .map(|p| p.screen);
            if let (Some(a), Some(b)) = (prev, point) {
                frame.stroke(
                    &Path::line(a, b),
                    Stroke::default().with_color(ring_color).with_width(1.0),
                );
            }
            prev = point;
        }
        for tick in 0..4usize {
            let angle = tick as f32 * std::f32::consts::FRAC_PI_2;
            let (c, sn) = (angle.cos(), angle.sin());
            let inner = canvas
                .camera
                .project((radius - 9.0) * c, 0.0, (radius - 9.0) * sn, bounds);
            let outer = canvas
                .camera
                .project((radius + 9.0) * c, 0.0, (radius + 9.0) * sn, bounds);
            if let (Some(a), Some(b)) = (inner, outer) {
                frame.stroke(
                    &Path::line(a.screen, b.screen),
                    Stroke::default().with_color(tick_color).with_width(1.4),
                );
            }
        }
    }
}

/// Ambient violet energy motes flowing along the highest-degree edges.
fn draw_ley_pulses(frame: &mut Frame, canvas: &GraphCanvas<'_>, bounds: Rectangle) {
    if !canvas.display.show_bloom || !canvas.display.show_edges {
        return;
    }
    let nodes = &canvas.graph.nodes;
    let mut scored: Vec<(usize, usize)> = canvas
        .graph
        .edges
        .iter()
        .enumerate()
        .map(|(i, e)| (nodes[e.source].degree + nodes[e.target].degree, i))
        .collect();
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (rank, (_, edge_index)) in scored.into_iter().take(16).enumerate() {
        let edge = &canvas.graph.edges[edge_index];
        let (na, nb) = (&nodes[edge.source], &nodes[edge.target]);
        let (Some(pa), Some(pb)) = (
            canvas.camera.project(na.x, na.y, na.z, bounds),
            canvas.camera.project(nb.x, nb.y, nb.z, bounds),
        ) else {
            continue;
        };
        let t = (canvas.anim_time * 0.35 + rank as f32 * 0.23).fract();
        let pos = Point::new(
            pa.screen.x + (pb.screen.x - pa.screen.x) * t,
            pa.screen.y + (pb.screen.y - pa.screen.y) * t,
        );
        frame.fill(&Path::circle(pos, 4.5), with_alpha(ACCENT, 0.10));
        frame.fill(&Path::circle(pos, 1.8), with_alpha(ACCENT_LIGHT, 0.45));
    }
}

fn draw_hud_hint(frame: &mut Frame, bounds: Rectangle) {
    frame.fill_text(Text {
        content: "Left-drag: Orbit · Right-drag: Pan · Scroll: Zoom · Click: Blast Radius"
            .to_owned(),
        position: Point::new(14.0, bounds.height - 24.0),
        color: with_alpha(TEXT_MUTED, 0.55),
        size: 10.5.into(),
        ..Text::default()
    });
}

fn draw_empty_hint(frame: &mut Frame, bounds: Rectangle) {
    frame.fill_text(Text {
        content:
            "No graph snapshot loaded yet. Run `warlock-ui --repo <path>` or sync a workspace."
                .to_owned(),
        position: Point::new(bounds.width / 2.0, bounds.height / 2.0),
        color: TEXT_MUTED,
        size: 14.0.into(),
        ..Text::default()
    });
}

fn draw_territories(frame: &mut Frame, canvas: &GraphCanvas<'_>, bounds: Rectangle) {
    if !canvas.display.show_territories {
        return;
    }
    for territory in &canvas.graph.territories {
        let Some(proj) = canvas
            .camera
            .project(territory.cx, territory.cy, territory.cz, bounds)
        else {
            continue;
        };
        let radius = territory.radius * proj.scale;
        let center = proj.screen;
        frame.fill(&Path::circle(center, radius), with_alpha(ACCENT, 0.045));
        frame.stroke(
            &Path::circle(center, radius),
            Stroke::default()
                .with_color(with_alpha(ACCENT, 0.22))
                .with_width(1.4),
        );
        frame.fill_text(Text {
            content: format!("{} ({})", territory.name, territory.count),
            position: Point::new(center.x - radius, center.y - radius - 16.0),
            color: with_alpha(TEXT_PRIMARY, 0.6),
            size: 11.0.into(),
            ..Text::default()
        });
    }
}

fn draw_edges(frame: &mut Frame, canvas: &GraphCanvas<'_>, bounds: Rectangle) {
    if !canvas.display.show_edges {
        return;
    }
    let isolated = canvas.isolated_set();
    let mut proj_map = vec![None; canvas.graph.nodes.len()];
    for (index, proj) in canvas.project_nodes(bounds) {
        proj_map[index] = Some(proj);
    }
    for (edge_index, edge) in canvas.graph.edges.iter().enumerate() {
        let (Some(pa), Some(pb)) = (proj_map[edge.source], proj_map[edge.target]) else {
            continue;
        };
        draw_single_edge(frame, canvas, edge_index, edge, pa, pb, &isolated);
    }
}

fn draw_single_edge(
    frame: &mut Frame,
    canvas: &GraphCanvas<'_>,
    edge_index: usize,
    edge: &crate::model::GraphEdge,
    pa: ProjectedPoint,
    pb: ProjectedPoint,
    isolated: &Option<HashSet<usize>>,
) {
    let is_traced = canvas.traced_edge(edge.source, edge.target);
    if let Some(set) = isolated
        && !(set.contains(&edge.source) && set.contains(&edge.target))
        && !is_traced
    {
        return;
    }
    let (a, b) = (pa.screen, pb.screen);
    let touches_selected = canvas
        .selected
        .is_some_and(|s| s == edge.source || s == edge.target);
    let touches_impacted = canvas
        .impacted
        .contains(&canvas.graph.nodes[edge.source].id)
        || canvas
            .impacted
            .contains(&canvas.graph.nodes[edge.target].id);
    let (color, width) = edge_style(is_traced, touches_selected, touches_impacted, pa, pb);
    frame.stroke(
        &Path::line(a, b),
        Stroke::default().with_color(color).with_width(width),
    );
    if is_traced || touches_selected || touches_impacted {
        draw_edge_pulse(frame, a, b, edge_index, canvas.anim_time, color);
    }
}

fn edge_style(
    is_traced: bool,
    touches_selected: bool,
    touches_impacted: bool,
    pa: ProjectedPoint,
    pb: ProjectedPoint,
) -> (Color, f32) {
    if is_traced {
        return (with_alpha(STATUS_OK, 0.9), 1.9);
    }
    if touches_selected {
        return (with_alpha(ACCENT_LIGHT, 0.85), 1.7);
    }
    if touches_impacted {
        return (with_alpha(SEVERITY_WARN, 0.7), 1.4);
    }
    let avg_scale = (pa.scale + pb.scale) / 2.0;
    (
        with_alpha(ACCENT, (0.30 * avg_scale).clamp(0.04, 0.35)),
        1.0,
    )
}

fn draw_edge_pulse(
    frame: &mut Frame,
    a: Point,
    b: Point,
    edge_index: usize,
    anim_time: f32,
    color: Color,
) {
    let t = (anim_time * 0.45 + edge_index as f32 * 0.37).fract();
    let pos = Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    frame.fill(&Path::circle(pos, 6.5), with_alpha(color, 0.18));
    frame.fill(&Path::circle(pos, 2.6), with_alpha(TEXT_PRIMARY, 0.9));
}

fn draw_nodes(frame: &mut Frame, canvas: &GraphCanvas<'_>, bounds: Rectangle) {
    let mut projected = canvas.project_nodes(bounds);
    projected.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth));
    let query = canvas.search_query.trim().to_lowercase();
    let isolated = canvas.isolated_set();
    for (index, proj) in projected {
        let node = &canvas.graph.nodes[index];
        let hidden = isolated.as_ref().is_some_and(|set| !set.contains(&index));
        draw_projected_node(frame, canvas, index, node, proj, &query, hidden);
    }
}

struct NodeView<'a> {
    canvas: &'a GraphCanvas<'a>,
    node: &'a GraphNode,
    index: usize,
    proj: ProjectedPoint,
    dimmed: bool,
    query: &'a str,
}

fn draw_projected_node(
    frame: &mut Frame,
    canvas: &GraphCanvas<'_>,
    index: usize,
    node: &GraphNode,
    proj: ProjectedPoint,
    query: &str,
    hidden: bool,
) {
    let dimmed = node_dimmed(canvas, node, query) || hidden;
    let view = NodeView {
        canvas,
        node,
        index,
        proj,
        dimmed,
        query,
    };
    if canvas.display.show_bloom && !dimmed && node_glows(canvas, index) {
        draw_bloom(frame, &view);
    }
    if canvas.traced_node(index) {
        draw_trace_ring(frame, &view);
    }
    draw_node_core(frame, &view);
    if should_label(&view) {
        draw_label(frame, &view);
    }
}

fn draw_trace_ring(frame: &mut Frame, view: &NodeView<'_>) {
    let radius = node_radius(view.node, view.proj.scale) + 3.0;
    frame.stroke(
        &Path::circle(view.proj.screen, radius),
        Stroke::default()
            .with_color(with_alpha(STATUS_OK, 0.8))
            .with_width(1.6),
    );
}

fn node_dimmed(canvas: &GraphCanvas<'_>, node: &GraphNode, query: &str) -> bool {
    let language_miss = canvas
        .display
        .language_filter
        .as_deref()
        .is_some_and(|f| !node.language.eq_ignore_ascii_case(f));
    let search_miss = !query.is_empty() && !node_matches(node, query);
    language_miss || search_miss
}

fn node_glows(canvas: &GraphCanvas<'_>, index: usize) -> bool {
    canvas.selected == Some(index)
        || canvas.hovered == Some(index)
        || canvas.impacted.contains(&canvas.graph.nodes[index].id)
        || canvas.graph.nodes[index].degree >= 4
}

fn node_base_color(view: &NodeView<'_>) -> Color {
    node_color(
        view.node,
        view.canvas.selected == Some(view.index),
        view.canvas.impacted.contains(&view.node.id),
    )
}

fn draw_bloom(frame: &mut Frame, view: &NodeView<'_>) {
    let base = node_base_color(view);
    let radius = node_radius(view.node, view.proj.scale);
    for (scale, alpha) in [(2.6, 0.05), (1.9, 0.08), (1.4, 0.12)] {
        frame.fill(
            &Path::circle(view.proj.screen, radius * scale),
            with_alpha(base, alpha),
        );
    }
}

fn draw_node_core(frame: &mut Frame, view: &NodeView<'_>) {
    let base = node_base_color(view);
    let radius = node_radius(view.node, view.proj.scale);
    let alpha = if view.dimmed { 0.12 } else { 1.0 };
    frame.fill(
        &Path::circle(view.proj.screen, radius),
        with_alpha(base, alpha),
    );
    let specular = Point::new(
        view.proj.screen.x - radius * 0.35,
        view.proj.screen.y - radius * 0.35,
    );
    let spec_alpha = if view.dimmed { 0.10 } else { 0.55 };
    frame.fill(
        &Path::circle(specular, radius * 0.28),
        with_alpha(TEXT_PRIMARY, spec_alpha),
    );
}

fn should_label(view: &NodeView<'_>) -> bool {
    if !view.canvas.display.show_labels || view.dimmed {
        return false;
    }
    view.canvas.selected == Some(view.index)
        || view.canvas.hovered == Some(view.index)
        || (!view.query.is_empty() && node_matches(view.node, view.query))
        || view.node.degree >= 4
        || view.proj.scale > 1.15
}

fn draw_label(frame: &mut Frame, view: &NodeView<'_>) {
    let radius = node_radius(view.node, view.proj.scale);
    frame.fill_text(Text {
        content: view.node.name.clone(),
        position: Point::new(view.proj.screen.x + radius + 4.0, view.proj.screen.y - 6.0),
        color: TEXT_PRIMARY,
        size: 11.0.into(),
        ..Text::default()
    });
}

fn draw_tooltip(frame: &mut Frame, canvas: &GraphCanvas<'_>, bounds: Rectangle) {
    let Some(index) = canvas.hovered else {
        return;
    };
    let Some(node) = canvas.graph.nodes.get(index) else {
        return;
    };
    let Some(proj) = canvas.project(node, bounds) else {
        return;
    };
    let lines = [
        node.name.clone(),
        format!("{} · {}", node.kind, node.language),
        node.path.clone(),
    ];
    let width = lines.iter().map(|l| l.len()).max().unwrap_or(8) as f32 * 6.3 + 20.0;
    let width = width.clamp(120.0, 380.0);
    let height = 60.0;
    let x = (proj.screen.x + 14.0).clamp(4.0, (bounds.width - width - 4.0).max(4.0));
    let y = (proj.screen.y - height - 12.0).clamp(4.0, (bounds.height - height - 4.0).max(4.0));
    let rect = Path::rounded_rectangle(
        Point::new(x, y),
        iced::Size::new(width, height),
        Radius::from(6.0),
    );
    frame.fill(&rect, with_alpha(BG_RAIL, 0.96));
    frame.stroke(
        &rect,
        Stroke::default()
            .with_color(with_alpha(ACCENT, 0.7))
            .with_width(1.2),
    );
    for (row, line) in lines.iter().enumerate() {
        let (color, size) = if row == 0 {
            (TEXT_PRIMARY, 12.5)
        } else {
            (TEXT_MUTED, 10.5)
        };
        frame.fill_text(Text {
            content: line.clone(),
            position: Point::new(x + 10.0, y + 8.0 + row as f32 * 17.0),
            color,
            size: size.into(),
            ..Text::default()
        });
    }
}
