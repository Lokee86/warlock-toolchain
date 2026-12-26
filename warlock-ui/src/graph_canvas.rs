use std::collections::{HashMap, HashSet};

use iced::border::Radius;
use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Theme, Vector};

use crate::art::{circle, diamond, line, star};
use crate::camera::{Camera3D, ProjectedPoint, light, magnification};
use crate::model::{DisplaySettings, GraphData, GraphNode};
use crate::theme::{Skin, alpha, colors};
use iced::{Size, alignment, color};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GraphEvent {
    SelectNode(Option<usize>),
    SelectRegion(Option<usize>),
    HoverRegion(Option<usize>),
    HoverNode(Option<usize>),
    Orbit(Vector),
    Pan(Vector),
    Zoom(f32),
}

pub struct GraphCanvas<'a> {
    pub layer: Option<crate::regions::Layer<'a>>,
    pub skin: Skin,
    pub overlay: crate::network::Overlay,
    pub findings: &'a [crate::model::PitlordFinding],
    pub graph: &'a GraphData,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub impacted: &'a HashSet<String>,
    pub traced: &'a [usize],
    pub finder: &'a crate::finder::State,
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
        let mut geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            let bounds = Rectangle::new(Point::ORIGIN, bounds.size());
            self.paint(frame, bounds, theme);
        });
        // Iced 0.13 translates the software canvas primitives but intersects
        // their clip with the window-space layer before translating it. Adjust
        // this draw's copy, even when a moved canvas reuses its cached frame.
        if let Geometry::<Renderer>::Secondary(iced_tiny_skia::Geometry::Cache(cache)) =
            &mut geometry
        {
            cache.clip_bounds = bounds;
        }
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
            return (canvas::event::Status::Ignored, self.hover(None));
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
            if self.layer.as_ref().is_some_and(|l| l.hovered.is_some()) {
                mouse::Interaction::Pointer
            } else {
                mouse::Interaction::Crosshair
            }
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
    if scroll == 0. {
        return (canvas::event::Status::Ignored, None);
    }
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
                Some(if self.layer.is_some() {
                    GraphEvent::SelectRegion(self.hit_test(cursor, bounds))
                } else {
                    GraphEvent::SelectNode(self.hit_test(cursor, bounds))
                }),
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
            // Keep the press origin until the whole gesture clears the
            // threshold. Pixel-by-pixel drags must not also select a node.
            if !state.drag_moved && last.distance(cursor) <= 1.5 {
                return (canvas::event::Status::Captured, None);
            }
            state.drag_moved = true;
            state.last_cursor = Some(cursor);
            let event = if button == mouse::Button::Left {
                GraphEvent::Orbit(delta)
            } else {
                GraphEvent::Pan(delta)
            };
            return (canvas::event::Status::Captured, Some(event));
        }
        let hovered = self.hit_test(cursor, bounds);
        (canvas::event::Status::Ignored, self.hover(hovered))
    }

    fn hover(&self, hovered: Option<usize>) -> Option<GraphEvent> {
        if let Some(layer) = &self.layer {
            (hovered != layer.hovered).then_some(GraphEvent::HoverRegion(hovered))
        } else {
            (hovered != self.hovered).then_some(GraphEvent::HoverNode(hovered))
        }
    }
}

#[derive(Default)]
pub struct CanvasInteraction {
    drag_button: Option<mouse::Button>,
    drag_moved: bool,
    last_cursor: Option<Point>,
}

impl GraphCanvas<'_> {
    fn neighbors(&self) -> HashSet<usize> {
        let mut set = HashSet::new();
        if let Some(i) = self.selected {
            set.insert(i);
            set.extend(
                self.graph.incoming[i]
                    .iter()
                    .map(|&e| self.graph.edges[e].source),
            );
            set.extend(
                self.graph.outgoing[i]
                    .iter()
                    .map(|&e| self.graph.edges[e].target),
            );
        }
        set.extend(self.impacted.iter().filter_map(|id| self.graph.ids.get(id)));
        set.extend(self.traced.iter().copied());
        set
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

    /// Spend detail on the part of the sky that is actually visible.
    /// The overview, progressively revealed stars and search hits all use
    /// the same coordinates. Only the draw list has a screen-space budget.
    pub fn project_nodes(&self, b: Rectangle) -> Vec<(usize, ProjectedPoint)> {
        let backdrop = self.layer.is_some();
        let mut view = VisibleStars::new(b);
        let filters = &self.finder.filters;
        if let Some(i) = self.finder.located().filter(|&i| filters.allows(i)) {
            view.insert(self, i, Priority::Pin);
        }
        if !backdrop {
            for i in self.selected.into_iter().chain(self.traced.iter().copied()) {
                if filters.allows(i) {
                    view.insert(self, i, Priority::Pin);
                }
            }
            let mut nearby: Vec<_> = self.neighbors().into_iter().collect();
            nearby.sort_unstable();
            for i in nearby {
                if filters.allows(i) {
                    view.insert(self, i, Priority::Related);
                }
            }
            if self.display.isolate_neighborhood && self.selected.is_some() {
                return view.stars;
            }
        }
        for (region, t) in self.graph.territories.iter().enumerate() {
            let members = filters.members(self.graph, region);
            if members.is_empty() {
                continue;
            }
            let count = detail(self.camera, t, b);
            for &i in members.iter().take(count) {
                if view.stars.len() >= view.budget {
                    return view.stars;
                }
                view.insert(self, i, Priority::Backdrop);
            }
        }
        view.stars
    }

    /// Nearest projected node to `cursor`, preferring the front-most hits.
    fn hit_test(&self, cursor: Point, bounds: Rectangle) -> Option<usize> {
        if let Some(layer) = &self.layer {
            return layer.hit(self, cursor, bounds);
        }
        let mut best: Option<(usize, f32, f32)> = None; // (index, dist_px, depth)
        for (index, proj) in self.project_nodes(bounds) {
            let dx = proj.screen.x - cursor.x;
            let dy = proj.screen.y - cursor.y;
            let dist = (dx * dx + dy * dy).sqrt();
            let node = &self.graph.nodes[index];
            let radius = node_radius(node, proj.depth) + 3.0;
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    Backdrop,
    Related,
    Impact,
    Pin,
}

struct VisibleStars {
    bounds: Rectangle,
    cells: HashMap<(i32, i32), (Priority, usize)>,
    ids: HashSet<usize>,
    budget: usize,
    stars: Vec<(usize, ProjectedPoint)>,
}

impl VisibleStars {
    fn new(bounds: Rectangle) -> Self {
        Self {
            bounds,
            cells: HashMap::new(),
            ids: HashSet::new(),
            stars: Vec::new(),
            budget: ((bounds.width * bounds.height / 220.) as usize).clamp(600, 6000),
        }
    }
    fn insert(&mut self, map: &GraphCanvas<'_>, i: usize, priority: Priority) {
        if priority != Priority::Pin && self.stars.len() >= self.budget {
            return;
        }
        let Some(p) = map.project(&map.graph.nodes[i], self.bounds) else {
            return;
        };
        if !self.bounds.contains(p.screen) || !self.ids.insert(i) {
            return;
        }
        let priority =
            if priority == Priority::Related && map.impacted.contains(&map.graph.nodes[i].id) {
                Priority::Impact
            } else {
                priority
            };
        self.insert_projected(i, p, priority);
    }
    fn insert_projected(&mut self, i: usize, p: ProjectedPoint, priority: Priority) {
        // Pins coexist. Other stars compete by relevance, then by depth.
        let cell = ((p.screen.x / 8.) as i32, (p.screen.y / 8.) as i32);
        if priority != Priority::Pin
            && let Some((rank, index)) = self.cells.get_mut(&cell)
        {
            if priority > *rank || (priority == *rank && p.depth < self.stars[*index].1.depth) {
                self.stars[*index] = (i, p);
                *rank = priority;
            }
            return;
        }
        self.cells.insert(cell, (priority, self.stars.len()));
        self.stars.push((i, p));
    }
}

fn detail(camera: &Camera3D, t: &crate::model::TerritoryCluster, b: Rectangle) -> usize {
    let Some(r) = camera.visible_radius([t.cx, t.cy, t.cz], t.radius, b) else {
        return 0;
    };
    t.overview.max((r * r / 139.) as usize).max(1).min(t.count)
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

// Inks on paper need their own hues. Scaling down the luminous palette
// makes several regions nearly identical, especially at a distance.
const INKS: [Color; 7] = [
    color!(0x481676),
    color!(0x003e82),
    color!(0x853209),
    color!(0x004d47),
    color!(0x8a104c),
    color!(0x26248b),
    color!(0x573222),
];

pub fn constellation(index: usize, skin: Skin) -> Color {
    match skin {
        Skin::Parchment => INKS[index % INKS.len()],
        Skin::Warlock => STARS[index % STARS.len()],
        Skin::Tide => STARS[(index + 1) % STARS.len()],
    }
}

pub fn depth_alpha(skin: Skin, depth: f32) -> f32 {
    // On paper size carries most of the perspective. Keep distant ink
    // legible even when the renderer blends in linear colour space.
    if skin == Skin::Parchment {
        0.875 + 0.125 * light(depth)
    } else {
        light(depth)
    }
}

fn node_radius(node: &GraphNode, depth: f32) -> f32 {
    ((1.10 + (node.degree.min(7) as f32) * 0.28) * magnification(depth)).clamp(0.7, 3.6)
}

impl GraphCanvas<'_> {
    fn pin_position(&self, b: Rectangle) -> Option<Point> {
        let i = self.finder.located()?;
        let point = self.project(&self.graph.nodes[i], b)?.screen;
        b.contains(point).then_some(point)
    }

    pub fn reserve_pin(&self, b: Rectangle, occupied: &mut Vec<Rectangle>) {
        if let Some(p) = self.pin_position(b) {
            occupied.push(Rectangle::new(
                p - Vector::new(26., 26.),
                Size::new(52., 52.),
            ));
            occupied.push(Rectangle::new(
                p - Vector::new(126., 58.),
                Size::new(252., 34.),
            ));
        }
    }

    fn draw_pin(&self, f: &mut Frame, b: Rectangle) {
        let Some(p) = self.pin_position(b) else {
            return;
        };
        let c = self.skin.colors();
        // Reserve gold for the change target when tracing a scenario.
        let ink = if self.layer.as_ref().is_some_and(|l| l.impact) {
            c.accent
        } else {
            c.gold
        };
        f.fill(&Path::circle(p, 26.), alpha(ink, 0.14));
        f.fill(&Path::circle(p, 17.), alpha(c.bg, 0.9));
        circle(f, p, 21., alpha(ink, 0.7), 1.);
        circle(f, p, 16., ink, 1.6);
        for offset in [Vector::new(21., 0.), Vector::new(0., 21.)] {
            diamond(f, p + offset, 3., ink);
            diamond(f, p - offset, 3., ink);
        }
        star(f, p, 14., ink);
        f.fill(&Path::circle(p, 3.2), c.text);
        if let Some(label) = self.finder.label(self.graph) {
            tag(
                f,
                p - Vector::new(0., 41.),
                label,
                ink,
                &mut Vec::new(),
                true,
                self.skin,
            );
        }
    }

    fn paint(&self, f: &mut Frame, b: Rectangle, t: &Theme) {
        let c = colors(t);
        let veil = match self.skin {
            Skin::Warlock => 0.,
            Skin::Tide => 0.53,
            Skin::Parchment => 1.,
        };
        if veil > 0. {
            f.fill_rectangle(Point::ORIGIN, b.size(), alpha(c.bg, veil));
        }
        crate::art::compass(f, c.gold, self.camera);
        if let Some(layer) = &self.layer {
            layer.paint(self, f, b);
            return self.draw_pin(f, b);
        }
        let mut ranked = self.project_nodes(b);
        let mut occupied = Vec::new();
        self.reserve_pin(b, &mut occupied);
        if self.display.show_territories {
            self.territories(f, b, &mut occupied, false);
        }
        if self.display.show_edges {
            self.edges(f, &ranked);
        }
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
            self.draw_node(f, i, p, hue);
        }
        self.mark_findings(f, &ranked);
        if self.display.show_labels {
            if self.display.show_territories {
                self.territories(f, b, &mut occupied, true);
            }
            self.labels(f, &ranked, &mut occupied);
        }
        self.draw_pin(f, b);
        if let Some(i) = self.hovered.filter(|&i| {
            ranked.iter().any(|(idx, _)| *idx == i)
                && self.selected != Some(i)
                && self.finder.located() != Some(i)
        }) && let Some(p) = self.project(&self.graph.nodes[i], b)
        {
            self.tooltip(f, &self.graph.nodes[i], p.screen, b);
        }
    }

    fn mark_findings(&self, f: &mut Frame, ranked: &[(usize, ProjectedPoint)]) {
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
            if let Some(&high) = flagged.get(self.graph.nodes[i].path.as_str()) {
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
            if self.finder.filters.members(self.graph, i).is_empty() {
                continue;
            }
            let Some(p) = self.camera.project(group.cx, group.cy, group.cz, b) else {
                continue;
            };
            let color = constellation(i, self.skin);
            let r = (group.radius * p.scale).max(8.);
            if r > b.width.max(b.height) {
                continue;
            }
            if !label_pass {
                if self.display.show_bloom {
                    let opacity = if self.skin == Skin::Parchment {
                        depth_alpha(self.skin, p.depth)
                    } else {
                        light(p.depth) * 0.72
                    };
                    crate::art::sphere(f, p.screen, r, color, opacity, self.skin);
                } else {
                    let opacity = if self.skin == Skin::Parchment {
                        0.82
                    } else {
                        light(p.depth) * 0.36
                    };
                    circle(f, p.screen, r, alpha(color, opacity), 1.25);
                }
                continue;
            }
            if (r >= 18. || self.graph.territories.len() < 8) && occupied.len() < 16 {
                let text = crate::regions::region_title(&group.name, self.graph);
                let at = p.screen - Vector::new(0., r + 5.);
                tag(f, at, text, color, occupied, true, self.skin);
            }
        }
    }

    fn edge_opacity(&self) -> f32 {
        if self.skin == Skin::Parchment {
            return if self.layer.is_some() {
                0.24
            } else if self.selected.is_some() {
                0.30
            } else {
                0.63
            };
        }
        if self.layer.is_some() {
            0.085 * (self.camera.distance / 300.).clamp(0.4, 1.)
        } else if self.selected.is_some() {
            0.12
        } else if self.camera.distance < 250. {
            0.14
        } else {
            0.22
        }
    }

    pub fn edges(&self, f: &mut Frame, stars: &[(usize, ProjectedPoint)]) {
        let c = self.skin.colors();
        let points: HashMap<_, _> = stars.iter().copied().collect();
        let mut remaining = 2600usize;
        for &(s, a) in stars {
            for &id in &self.graph.outgoing[s] {
                let d = self.graph.edges[id].target;
                let Some(&b) = points.get(&d) else { continue };
                let background = self.layer.is_some();
                if background && self.graph.nodes[s].cluster != self.graph.nodes[d].cluster {
                    continue;
                }
                let traced = !background && self.traced_edge(s, d);
                let selected = !background && self.selected.is_some_and(|i| s == i || d == i);
                let (color, width) = if traced {
                    (c.ok, 2.2)
                } else if selected {
                    (c.gold, 1.65)
                } else if remaining == 0 {
                    continue;
                } else {
                    remaining -= 1;
                    (
                        alpha(
                            c.accent,
                            self.edge_opacity() * depth_alpha(self.skin, a.depth.max(b.depth)),
                        ),
                        1.,
                    )
                };
                line(f, a.screen, b.screen, color, width);
                if traced || selected {
                    diamond(f, a.screen + (b.screen - a.screen) * 0.7, 3.5, color);
                }
            }
        }
    }

    fn star_color(&self, i: usize, hue: Color, depth: f32, impacted: bool, traced: bool) -> Color {
        let c = self.skin.colors();
        if traced {
            c.ok
        } else if self.selected == Some(i) {
            c.gold
        } else if impacted {
            c.warn
        } else if self.hovered == Some(i) {
            hue
        } else {
            alpha(hue, depth_alpha(self.skin, depth))
        }
    }

    fn draw_node(&self, f: &mut Frame, i: usize, p: ProjectedPoint, hue: Color) {
        let node = &self.graph.nodes[i];
        let selected = self.selected == Some(i);
        let focus = selected || self.hovered == Some(i);
        let impacted = self.impacted.contains(&node.id);
        let point = p.screen;
        let r = node_radius(node, p.depth);
        let traced = self.traced_node(i);
        let color = self.star_color(i, hue, p.depth, impacted, traced);
        let k = color.a;
        let bright = focus || impacted || node.degree >= 4;
        let paper = self.skin == Skin::Parchment;
        let r = if focus {
            r.max(6.)
        } else if paper {
            r.max(1.7)
        } else {
            r
        };
        if paper {
            f.fill(&Path::circle(point, r + 1.), self.skin.colors().panel);
        } else if self.display.show_bloom {
            if bright && (focus || p.scale < 2. || impacted) {
                f.fill(&Path::circle(point, 3.9 * r), alpha(color, 0.09 * k));
            }
            f.fill(&Path::circle(point, 2.1 * r), alpha(color, 0.13 * k));
        }
        self.star_body(f, point, r, color, focus || traced, bright);
    }

    fn star_body(
        &self,
        f: &mut Frame,
        point: Point,
        r: f32,
        color: Color,
        ring: bool,
        bright: bool,
    ) {
        let paper = self.skin == Skin::Parchment;
        if ring {
            circle(f, point, r + 5., color, if paper { 1.8 } else { 1.35 });
        }
        if bright {
            star(f, point, r * 2.25, color);
        }
        f.fill(&Path::circle(point, r), color);
        if bright && !paper {
            f.fill(&Path::circle(point, r * 0.5), alpha(Color::WHITE, color.a));
        }
    }

    fn labels(&self, f: &mut Frame, ranked: &[(usize, ProjectedPoint)], used: &mut Vec<Rectangle>) {
        let mut shown = 0;
        for &(i, p) in ranked.iter().rev() {
            let node = &self.graph.nodes[i];
            if self.hovered == Some(i) || self.finder.located() == Some(i) {
                continue;
            }
            let focus = self.selected == Some(i) || self.traced_node(i);
            if !(focus || p.scale > 1.65 || self.graph.nodes.len() < 32) {
                continue;
            }
            if shown < 14 || focus {
                let label = short(&node.name, 26);
                let pos = p.screen + Vector::new(0., node_radius(node, p.depth) + 17.);
                if tag(
                    f,
                    pos,
                    label,
                    self.skin.colors().text,
                    used,
                    false,
                    self.skin,
                ) {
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
                font: self.skin.map_font(),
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
    skin: Skin,
) -> bool {
    let advance = if skin == Skin::Parchment { 7.6 } else { 6.8 };
    let w = label.chars().count() as f32 * advance + 16.;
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
    let fill = if skin != Skin::Parchment {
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
        font: skin.map_font(),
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
    fn depth_breaks_ties_but_never_displaces_an_impact_or_pin() {
        let b = Rectangle::with_size(Size::new(800., 600.));
        let c = Camera3D::default();
        let front = c.project(0., 0., -70., b).unwrap();
        let rear = c.project(0., 0., 80., b).unwrap();
        for priority in [Priority::Backdrop, Priority::Impact, Priority::Pin] {
            let mut view = VisibleStars::new(b);
            view.insert_projected(0, rear, priority);
            view.insert_projected(1, front, Priority::Backdrop);
            view.insert_projected(2, rear, Priority::Backdrop);
            assert_eq!(view.stars.len(), 1);
            assert_eq!(view.stars[0].0, usize::from(priority == Priority::Backdrop));
        }
    }

    fn test_map<'a>(
        graph: &'a GraphData,
        cache: &'a canvas::Cache,
        camera: &'a Camera3D,
        finder: &'a crate::finder::State,
        impacted: &'a HashSet<String>,
        display: &'a DisplaySettings,
    ) -> GraphCanvas<'a> {
        GraphCanvas {
            layer: None,
            skin: Skin::Parchment,
            overlay: crate::network::Overlay::Off,
            findings: &[],
            graph,
            selected: None,
            hovered: None,
            impacted,
            traced: &[],
            finder,
            camera,
            display,
            cache,
        }
    }

    #[test]
    fn software_clip_tracks_a_moved_canvas_on_cache_hits() {
        let renderer = Renderer::Secondary(iced_tiny_skia::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.),
        ));
        let graph = crate::model::test_graph(&serde_json::json!({"nodes":[]}));
        let cache = canvas::Cache::default();
        let (camera, finder, impacted, display) = Default::default();
        let map = test_map(&graph, &cache, &camera, &finder, &impacted, &display);
        for origin in [Point::ORIGIN, Point::new(218., 142.), Point::new(80., 110.)] {
            let bounds = Rectangle::new(origin, Size::new(700., 600.));
            let geometry = map.draw(
                &Default::default(),
                &renderer,
                &Theme::Dark,
                bounds,
                mouse::Cursor::Unavailable,
            );
            let Geometry::<Renderer>::Secondary(iced_tiny_skia::Geometry::Cache(frame)) =
                &geometry[0]
            else {
                panic!("expected cached software geometry");
            };
            assert_eq!(frame.clip_bounds, bounds);
        }
    }

    #[test]
    fn slow_drags_do_not_click_and_horizontal_scroll_does_not_zoom() {
        let graph = crate::model::test_graph(&serde_json::json!({"nodes":[]}));
        let (cache, camera, finder, impacted, display) = Default::default();
        let map = test_map(&graph, &cache, &camera, &finder, &impacted, &display);
        let b = Rectangle::with_size(Size::new(640., 480.));
        let mut state = CanvasInteraction::default();
        let left = mouse::Button::Left;
        button_pressed(&mut state, left, Point::ORIGIN);
        assert!(
            map.cursor_moved(&mut state, Point::new(1., 0.), b)
                .1
                .is_none()
        );
        let end = Point::new(2., 0.);
        assert_eq!(
            map.cursor_moved(&mut state, end, b).1,
            Some(GraphEvent::Orbit(Vector::new(2., 0.)))
        );
        assert!(map.button_released(&mut state, left, end, b).1.is_none());
        assert!(
            wheel_scrolled(mouse::ScrollDelta::Lines { x: 1., y: 0. })
                .1
                .is_none()
        );
    }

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
        let (cache, finder, impacted, display) = Default::default();
        let mut map = test_map(&graph, &cache, &camera, &finder, &impacted, &display);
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
        let mut filtered = crate::finder::State::new(&graph);
        filtered.filters.apply(
            &crate::model::WorkspaceSnapshot {
                graph: graph.clone(),
                ..Default::default()
            },
            crate::filters::Change::Kind(Some("absent".to_string())),
        );
        map.finder = &filtered;
        assert_eq!(click(&map), Some(GraphEvent::SelectNode(None)));
    }
    #[test]
    fn zoom_reveals_more_stars_and_search_finds_symbols_beyond_the_overview() {
        let nodes: Vec<_> = (0..12_000)
            .map(
                |i| serde_json::json!({"node_id":i,"name":format!("star{i}"),"path":"src/main.rs"}),
            )
            .collect();
        let graph = crate::model::test_graph(&serde_json::json!({"nodes":nodes}));
        let t = &graph.territories[0];
        let b = Rectangle::new(Point::ORIGIN, Size::new(1200., 850.));
        let far = Camera3D::default();
        let close = Camera3D {
            target: [t.cx, t.cy, t.cz],
            distance: t.radius * 1.8,
            ..Default::default()
        };
        let (cache, finder, impacted, display) = Default::default();
        let mut map = test_map(&graph, &cache, &far, &finder, &impacted, &display);
        let overview = map.project_nodes(b);
        assert!(overview.iter().all(|(i, _)| *i != 11999));
        map.camera = &close;
        let detail = map.project_nodes(b);
        assert!(detail.len() > overview.len());
        assert!(detail.len() > crate::model::OVERVIEW_STARS);
        assert!(detail.len() <= VisibleStars::new(b).budget);
        map.camera = &far;
        let mut finder = crate::finder::State::new(&graph);
        finder.search(&graph, "star11999".to_string());
        map.finder = &finder;
        assert_eq!(map.project_nodes(b).len(), overview.len());
        let mut picked = crate::finder::State::new(&graph);
        picked.search(&graph, "star11999".to_string());
        assert!(picked.pick(0));
        map.finder = &picked;
        let hits = map.project_nodes(b);
        assert!(hits.len() > 1);
        assert_eq!(map.hit_test(hits[0].1.screen, b), Some(11999));
        let unpinned = Default::default();
        map.finder = &unpinned;
        map.selected = Some(11999);
        assert!(
            map.project_nodes(b)
                .iter()
                .any(|(i, p)| *i == 11999 && p.screen == hits[0].1.screen)
        );
    }
}
