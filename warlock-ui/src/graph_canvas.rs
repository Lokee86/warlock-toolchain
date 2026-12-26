use std::collections::HashSet;

use iced::border::Radius;
use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Theme, Vector};

use crate::art::{circle, diamond, line, star};
use crate::camera::{Camera3D, ProjectedPoint};
use crate::model::{DisplaySettings, GraphData, GraphNode};
use crate::theme::{Skin, alpha, colors};
use iced::{Size, alignment, color};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GraphEvent {
    SelectNode(Option<usize>),
    HoverNode(Option<usize>),
    Orbit(Vector),
    Pan(Vector),
    Zoom(f32),
}

pub struct GraphCanvas<'a> {
    pub skin: Skin,
    pub overlay: crate::network::Overlay,
    pub findings: &'a [crate::model::PitlordFinding],
    pub graph: &'a GraphData,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub impacted: &'a HashSet<String>,
    pub traced: &'a [usize],
    pub search_query: &'a str,
    pub camera: &'a Camera3D,
    pub display: &'a DisplaySettings,
    pub cache: &'a canvas::Cache,
}

impl canvas::Program<GraphEvent> for GraphCanvas<'_> {
    type State = CanvasInteraction;

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            let bounds = Rectangle::new(Point::ORIGIN, bounds.size());
            self.paint(frame, bounds, theme);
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
            return (
                canvas::event::Status::Ignored,
                self.hovered.map(|_| GraphEvent::HoverNode(None)),
            );
        };
        let bounds = Rectangle::new(Point::ORIGIN, bounds.size());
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
        let query = self.search_query.trim().to_lowercase();
        let isolated = self.isolated_set();
        for (index, proj) in self.project_nodes(bounds) {
            let dx = proj.screen.x - cursor.x;
            let dy = proj.screen.y - cursor.y;
            let dist = (dx * dx + dy * dy).sqrt();
            let node = &self.graph.nodes[index];
            if !self.visible(index, &query, &isolated) {
                continue;
            }
            let radius = node_radius(node, proj.scale) + 3.0;
            if dist > radius.max(10.0) {
                continue;
            }
            let better = best
                .map(|(_, d, depth)| dist < d || (dist == d && depth > proj.depth))
                .unwrap_or(true);
            if better {
                best = Some((index, dist, proj.depth));
            }
        }
        best.map(|(index, _, _)| index)
    }
}

const STARS: [Color; 7] = [
    color!(0xc89aff),
    color!(0x72dafa),
    color!(0xffbc71),
    color!(0x7fefc0),
    color!(0xff95be),
    color!(0x90aaff),
    color!(0xede399),
];

pub fn constellation(index: usize, skin: Skin) -> Color {
    let base = STARS[(index + usize::from(skin == Skin::Tide)) % STARS.len()];
    if skin == Skin::Parchment {
        Color::from_rgb(base.r * 0.5, base.g * 0.42, base.b * 0.55)
    } else {
        base
    }
}

fn node_radius(node: &GraphNode, scale: f32) -> f32 {
    ((1.30 + (node.degree.min(7) as f32) * 0.42) * scale.sqrt()).clamp(1.2, 10.)
}

impl GraphCanvas<'_> {
    fn visible(&self, i: usize, query: &str, isolated: &Option<HashSet<usize>>) -> bool {
        let node = &self.graph.nodes[i];
        self.display
            .language_filter
            .as_ref()
            .is_none_or(|l| l == &node.language)
            && (query.is_empty()
                || node.name.to_lowercase().contains(query)
                || node.path.to_lowercase().contains(query))
            && isolated.as_ref().is_none_or(|set| set.contains(&i))
    }

    fn paint(&self, f: &mut Frame, b: Rectangle, t: &Theme) {
        let c = colors(t);
        let veil = match self.skin {
            Skin::Warlock => 0.,
            Skin::Tide => 0.53,
            Skin::Parchment => 0.96,
        };
        if veil > 0. {
            f.fill_rectangle(Point::ORIGIN, b.size(), alpha(c.bg, veil));
        }
        crate::art::compass(f, b.size(), c.gold);
        let isolated = self.isolated_set();
        let query = self.search_query.trim().to_lowercase();
        let visible: Vec<_> = (0..self.graph.nodes.len())
            .map(|i| self.visible(i, &query, &isolated))
            .collect();
        let projections: Vec<_> = self
            .graph
            .nodes
            .iter()
            .map(|n| self.project(n, b))
            .collect();
        let mut occupied = Vec::new();
        if self.display.show_territories {
            self.territories(f, b, &mut occupied, false);
        }
        if self.display.show_edges {
            self.edges(f, &projections, &visible);
        }
        let mut ranked: Vec<_> = projections
            .into_iter()
            .enumerate()
            .filter_map(|(i, p)| p.filter(|p| b.contains(p.screen)).map(|p| (i, p)))
            .collect();
        ranked.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth));
        let hues: std::collections::HashMap<_, _> = self
            .graph
            .territories
            .iter()
            .enumerate()
            .map(|(i, t)| (t.name.as_str(), constellation(i, self.skin)))
            .collect();
        for &(i, p) in &ranked {
            let n = &self.graph.nodes[i];
            let hue = hues.get(n.cluster.as_str()).copied().unwrap_or(c.accent);
            self.draw_node(f, i, p, visible[i], hue);
        }
        self.mark_findings(f, &ranked, &visible);
        if self.display.show_labels {
            if self.display.show_territories {
                self.territories(f, b, &mut occupied, true);
            }
            self.labels(f, &ranked, &visible, &mut occupied);
        }
        if let Some(i) = self
            .hovered
            .filter(|&i| visible.get(i) == Some(&true) && self.selected != Some(i))
            && let Some(p) = self.project(&self.graph.nodes[i], b)
        {
            self.tooltip(f, &self.graph.nodes[i], p.screen, b);
        }
    }

    fn mark_findings(&self, f: &mut Frame, ranked: &[(usize, ProjectedPoint)], visible: &[bool]) {
        if self.overlay == crate::network::Overlay::Off {
            return;
        }
        let c = self.skin.colors();
        let mut flagged = std::collections::HashMap::<&str, bool>::new();
        for issue in self
            .findings
            .iter()
            .filter(|issue| self.overlay.shows(issue))
        {
            let high = crate::views::severity_class(&issue.severity) == "high";
            *flagged.entry(issue.path.as_str()).or_default() |= high;
        }
        for &(i, p) in ranked {
            if let Some(&high) = flagged.get(self.graph.nodes[i].path.as_str())
                && visible[i]
            {
                diamond(
                    f,
                    p.screen + Vector::new(4., -4.),
                    3.,
                    if high { c.error } else { c.warn },
                );
            }
        }
    }

    fn territories(
        &self,
        f: &mut Frame,
        b: Rectangle,
        occupied: &mut Vec<Rectangle>,
        label_pass: bool,
    ) {
        for (i, group) in self.graph.territories.iter().enumerate() {
            let Some(p) = self.camera.project(group.cx, group.cy, group.cz, b) else {
                continue;
            };
            let color = constellation(i, self.skin);
            let r = (group.radius * p.scale).max(8.);
            if r > b.width.max(b.height) {
                continue;
            }
            if !label_pass {
                f.fill(&Path::circle(p.screen, r), alpha(color, 0.04));
                circle(f, p.screen, r, alpha(color, 0.24), 1.15);
                if self.display.show_bloom {
                    circle(f, p.screen, r + 3., alpha(color, 0.11), 1.05);
                    for a in [0., std::f32::consts::PI] {
                        diamond(
                            f,
                            p.screen + Vector::new(a.cos() * r, 0.),
                            2.8,
                            alpha(color, 0.9),
                        );
                    }
                }
                continue;
            }
            if (r >= 18. || self.graph.territories.len() < 8) && occupied.len() < 16 {
                let text = short(&group.name, 21);
                let at = p.screen - Vector::new(0., r + 5.);
                tag(f, at, text, color, occupied, true);
            }
        }
    }

    fn edges(&self, f: &mut Frame, projected: &[Option<ProjectedPoint>], visible: &[bool]) {
        let c = self.skin.colors();
        for edge in &self.graph.edges {
            let (s, d) = (edge.source, edge.target);
            let (Some(a), Some(b)) = (projected[s], projected[d]) else {
                continue;
            };
            let traced = self.traced_edge(s, d);
            let selected = self.selected.is_some_and(|i| s == i || d == i);
            if !traced && !selected && !(visible[s] && visible[d]) {
                continue;
            }
            let (color, width) = if traced {
                (c.ok, 2.2)
            } else if selected {
                (c.gold, 1.65)
            } else {
                (
                    alpha(c.accent, if self.selected.is_some() { 0.12 } else { 0.32 }),
                    1.,
                )
            };
            line(f, a.screen, b.screen, color, width);
            if traced || selected {
                diamond(f, a.screen + (b.screen - a.screen) * 0.7, 3.5, color);
            }
        }
    }

    fn star_color(&self, i: usize, hue: Color, impacted: bool) -> Color {
        let c = self.skin.colors();
        if self.traced_node(i) {
            c.ok
        } else if self.selected == Some(i) {
            c.gold
        } else if impacted {
            c.warn
        } else {
            hue
        }
    }

    fn draw_node(&self, f: &mut Frame, i: usize, p: ProjectedPoint, visible: bool, hue: Color) {
        let node = &self.graph.nodes[i];
        let selected = self.selected == Some(i);
        let focus = selected || self.hovered == Some(i);
        let impacted = self.impacted.contains(&node.id);
        let point = p.screen;
        let r = node_radius(node, p.scale);
        if !visible && !focus {
            f.fill(&Path::circle(point, r), alpha(hue, 0.115));
            return;
        }
        let color = self.star_color(i, hue, impacted);
        let bright = focus || impacted || node.degree >= 4;
        let r = if focus { r.max(6.) } else { r };
        if self.display.show_bloom {
            if bright {
                f.fill(&Path::circle(point, 3.9 * r), alpha(color, 0.09));
            }
            f.fill(&Path::circle(point, 2.1 * r), alpha(color, 0.13));
        }
        if focus || self.traced_node(i) {
            circle(f, point, r + 5., color, 1.35);
        }
        if bright {
            star(f, point, r * 2.25, color);
        }
        f.fill(&Path::circle(point, r), color);
        if bright {
            f.fill(&Path::circle(point, r * 0.5), Color::WHITE);
        }
    }

    fn labels(
        &self,
        f: &mut Frame,
        ranked: &[(usize, ProjectedPoint)],
        visible: &[bool],
        used: &mut Vec<Rectangle>,
    ) {
        let mut shown = 0;
        for &(i, p) in ranked.iter().rev() {
            let node = &self.graph.nodes[i];
            if !visible[i] || self.hovered == Some(i) {
                continue;
            }
            let focus = self.selected == Some(i) || self.traced_node(i);
            if !(focus
                || !self.search_query.is_empty()
                || p.scale > 1.65
                || self.graph.nodes.len() < 32)
            {
                continue;
            }
            if shown < 14 || focus {
                let label = short(&node.name, 26);
                let pos = p.screen + Vector::new(0., node_radius(node, p.scale) + 17.);
                if tag(f, pos, label, self.skin.colors().text, used, false) {
                    shown += 1;
                }
            }
        }
    }

    fn tooltip(&self, f: &mut Frame, node: &GraphNode, p: Point, b: Rectangle) {
        let c = self.skin.colors();
        let w = b.width.min(285.);
        let at = Point::new((p.x + 14.).min(b.width - w), (p.y - 83.).max(0.));
        let panel = Path::rounded_rectangle(at, Size::new(w, 71.), Radius::from(6.));
        f.fill(&panel, c.rail);
        f.stroke(&panel, Stroke::default().with_color(c.gold).with_width(1.));
        let location = match node.line {
            Some(n) => format!("{}:{n}", node.path),
            None => node.path.clone(),
        };
        for (j, (label, color)) in [
            (short(&node.name, 33), c.gold),
            (format!("{}  ·  {}", node.kind, node.language), c.text),
            (short(&location, 39), c.muted),
        ]
        .into_iter()
        .enumerate()
        {
            f.fill_text(Text {
                content: label,
                color,
                position: at + Vector::new(10., 8. + 18. * j as f32),
                size: 12.0.into(),
                ..Default::default()
            });
        }
    }
}

pub fn short(value: &str, limit: usize) -> String {
    if value.chars().count() > limit {
        format!("{}…", value.chars().take(limit - 1).collect::<String>())
    } else {
        value.into()
    }
}

fn tag(
    f: &mut Frame,
    p: Point,
    label: String,
    ink: Color,
    used: &mut Vec<Rectangle>,
    territory: bool,
) -> bool {
    let w = label.chars().count() as f32 * 6.8 + 16.;
    let rect = Rectangle::new(p - Vector::new(w / 2., 10.), Size::new(w, 20.));
    if rect.x < 2.
        || rect.y < 2.
        || rect.x + w > f.width() - 2.
        || rect.y + 20. > f.height() - 2.
        || used.iter().any(|r| r.intersects(&rect))
    {
        return false;
    }
    used.push(rect);
    let panel = Path::rounded_rectangle(rect.position(), rect.size(), Radius::from(4.));
    let dark = ink.r + ink.g + ink.b > 1.65;
    let fill = if dark {
        color!(0x110f21)
    } else {
        color!(0xfbf4e5)
    };
    f.fill(&panel, alpha(fill, 0.94));
    if territory {
        f.stroke(
            &panel,
            Stroke::default().with_color(alpha(ink, 0.5)).with_width(1.),
        );
    }
    f.fill_text(Text {
        content: label,
        position: p,
        color: ink,
        size: 12.0.into(),
        horizontal_alignment: alignment::Horizontal::Center,
        vertical_alignment: alignment::Vertical::Center,
        ..Default::default()
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::canvas::Program;

    #[test]
    fn click_uses_canvas_origin_once_and_ignores_filtered_stars() {
        let graph = crate::model::test_graph(&serde_json::json!({
            "nodes": [{"node_id": 7, "name": "example", "path": "a.rs"}]
        }));
        let camera = Camera3D::default();
        let bounds = Rectangle::new(Point::new(218., 142.), Size::new(700., 600.));
        let n = &graph.nodes[0];
        let cursor =
            mouse::Cursor::Available(camera.project(n.x, n.y, n.z, bounds).unwrap().screen);
        let mut map = GraphCanvas {
            skin: Skin::Warlock,
            overlay: crate::network::Overlay::Off,
            findings: &[],
            graph: &graph,
            selected: None,
            hovered: None,
            impacted: &HashSet::new(),
            traced: &[],
            search_query: "",
            camera: &camera,
            display: &DisplaySettings::default(),
            cache: &canvas::Cache::default(),
        };
        let click = |map: &GraphCanvas<'_>| {
            let mut state = CanvasInteraction::default();
            let left = mouse::Button::Left;
            map.update(
                &mut state,
                Event::Mouse(mouse::Event::ButtonPressed(left)),
                bounds,
                cursor,
            );
            map.update(
                &mut state,
                Event::Mouse(mouse::Event::ButtonReleased(left)),
                bounds,
                cursor,
            )
            .1
        };
        assert_eq!(click(&map), Some(GraphEvent::SelectNode(Some(0))));
        map.search_query = "absent";
        assert_eq!(click(&map), Some(GraphEvent::SelectNode(None)));
    }
}
