use std::collections::HashSet;

use iced::mouse;
use iced::widget::canvas::{self, Cache, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Theme, Vector};

use crate::model::GraphData;
use crate::theme::{
    ACCENT, ACCENT_LIGHT, BG_CANVAS, SEVERITY_WARN, TEXT_MUTED, TEXT_PRIMARY, language_color,
};

#[derive(Debug, Clone)]
pub enum GraphEvent {
    SelectNode(Option<usize>),
    HoverNode(Option<usize>),
    Pan(Vector),
    Zoom { factor: f32, cursor: Point },
}

#[derive(Debug, Default)]
pub struct CanvasInteraction {
    dragging: bool,
    drag_moved: bool,
    last_cursor: Point,
}

struct NodeView {
    base_radius: f32,
    show_labels: bool,
    has_focus: bool,
}

pub struct GraphCanvas<'a> {
    pub graph: &'a GraphData,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub impacted: &'a HashSet<String>,
    pub search_query: &'a str,
    pub pan: Vector,
    pub zoom: f32,
    pub cache: &'a Cache,
}

impl<'a> GraphCanvas<'a> {
    fn world_to_screen(&self, bounds: Rectangle, x: f32, y: f32) -> Point {
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        Point::new(
            cx + (x + self.pan.x) * self.zoom,
            cy + (y + self.pan.y) * self.zoom,
        )
    }

    fn hit_test(&self, bounds: Rectangle, cursor: Point) -> Option<usize> {
        let radius = (8.0 * self.zoom).clamp(6.0, 18.0) + 4.0;
        let radius_sq = radius * radius;
        for (index, node) in self.graph.nodes.iter().enumerate().rev() {
            let p = self.world_to_screen(bounds, node.x, node.y);
            let dx = cursor.x - p.x;
            let dy = cursor.y - p.y;
            if dx * dx + dy * dy <= radius_sq {
                return Some(index);
            }
        }
        None
    }

    fn matches_filter(&self, name: &str, path: &str) -> bool {
        if self.search_query.is_empty() {
            return true;
        }
        let needle = self.search_query.to_ascii_lowercase();
        name.to_ascii_lowercase().contains(&needle) || path.to_ascii_lowercase().contains(&needle)
    }

    fn draw_edges(&self, frame: &mut Frame, bounds: Rectangle) {
        let has_focus = self.selected.is_some();
        for edge in &self.graph.edges {
            let src = &self.graph.nodes[edge.source];
            let dst = &self.graph.nodes[edge.target];
            let p1 = self.world_to_screen(bounds, src.x, src.y);
            let p2 = self.world_to_screen(bounds, dst.x, dst.y);
            let touches_selected =
                self.selected == Some(edge.source) || self.selected == Some(edge.target);
            let touches_impact = self.impacted.contains(&src.id) || self.impacted.contains(&dst.id);
            let (color, width) = if touches_selected {
                (
                    Color::from_rgba(ACCENT_LIGHT.r, ACCENT_LIGHT.g, ACCENT_LIGHT.b, 0.85),
                    1.8,
                )
            } else if touches_impact {
                (
                    Color::from_rgba(SEVERITY_WARN.r, SEVERITY_WARN.g, SEVERITY_WARN.b, 0.65),
                    1.4,
                )
            } else if has_focus {
                (Color::from_rgba(0.35, 0.32, 0.45, 0.14), 0.7)
            } else {
                (Color::from_rgba(0.45, 0.40, 0.58, 0.28), 0.9)
            };
            frame.stroke(
                &Path::line(p1, p2),
                Stroke::default().with_color(color).with_width(width),
            );
        }
    }

    fn draw_nodes(&self, frame: &mut Frame, bounds: Rectangle) {
        let view = NodeView {
            base_radius: (5.5 * self.zoom).clamp(3.0, 14.0),
            show_labels: self.zoom >= 0.85 || self.graph.nodes.len() <= 60,
            has_focus: self.selected.is_some() || !self.search_query.is_empty(),
        };

        for (index, node) in self.graph.nodes.iter().enumerate() {
            self.draw_node(frame, bounds, index, node, &view);
        }
    }

    fn draw_node(
        &self,
        frame: &mut Frame,
        bounds: Rectangle,
        index: usize,
        node: &crate::model::GraphNode,
        view: &NodeView,
    ) {
        let center = self.world_to_screen(bounds, node.x, node.y);
        if center.x < -40.0
            || center.y < -40.0
            || center.x > bounds.width + 40.0
            || center.y > bounds.height + 40.0
        {
            return;
        }
        let matched = self.matches_filter(&node.name, &node.path);
        let fill = self.node_fill(index, node, matched, view.has_focus);
        let radius = self.node_radius(index, node, view.base_radius);
        self.draw_halo(frame, center, index, node, radius);
        frame.fill(&Path::circle(center, radius), fill);
        self.draw_label(frame, center, index, node, radius, view);
    }

    fn node_fill(
        &self,
        index: usize,
        node: &crate::model::GraphNode,
        matched: bool,
        has_focus: bool,
    ) -> Color {
        let base_color = language_color(&node.language);
        if self.selected == Some(index) {
            ACCENT_LIGHT
        } else if self.impacted.contains(&node.id) {
            SEVERITY_WARN
        } else if has_focus && !matched {
            Color::from_rgba(base_color.r, base_color.g, base_color.b, 0.22)
        } else {
            base_color
        }
    }

    fn node_radius(&self, index: usize, node: &crate::model::GraphNode, base_radius: f32) -> f32 {
        if self.selected == Some(index) {
            base_radius * 1.45
        } else if self.hovered == Some(index) || self.impacted.contains(&node.id) {
            base_radius * 1.2
        } else {
            base_radius
        }
    }

    fn draw_halo(
        &self,
        frame: &mut Frame,
        center: Point,
        index: usize,
        node: &crate::model::GraphNode,
        radius: f32,
    ) {
        if !(self.selected == Some(index) || self.impacted.contains(&node.id)) {
            return;
        }
        let halo = Path::circle(center, radius + 4.5);
        let halo_color = if self.selected == Some(index) {
            Color::from_rgba(ACCENT.r, ACCENT.g, ACCENT.b, 0.35)
        } else {
            Color::from_rgba(SEVERITY_WARN.r, SEVERITY_WARN.g, SEVERITY_WARN.b, 0.28)
        };
        frame.fill(&halo, halo_color);
    }

    fn draw_label(
        &self,
        frame: &mut Frame,
        center: Point,
        index: usize,
        node: &crate::model::GraphNode,
        radius: f32,
        view: &NodeView,
    ) {
        let visible = view.show_labels
            || self.selected == Some(index)
            || self.hovered == Some(index)
            || (self.matches_filter(&node.name, &node.path) && !self.search_query.is_empty());
        if !visible {
            return;
        }
        frame.fill_text(Text {
            content: node.name.clone(),
            position: Point::new(center.x + radius + 5.0, center.y - 6.0),
            color: if self.selected == Some(index) || self.hovered == Some(index) {
                TEXT_PRIMARY
            } else {
                TEXT_MUTED
            },
            size: iced::Pixels(11.5),
            ..Default::default()
        });
    }
}

impl<'a> canvas::Program<GraphEvent> for GraphCanvas<'a> {
    type State = CanvasInteraction;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<GraphEvent>) {
        let Some(cursor_pos) = cursor.position_in(bounds) else {
            if state.dragging {
                state.dragging = false;
            }
            return (canvas::event::Status::Ignored, None);
        };

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.dragging = true;
                state.drag_moved = false;
                state.last_cursor = cursor_pos;
                (canvas::event::Status::Captured, None)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let was_click = state.dragging && !state.drag_moved;
                state.dragging = false;
                if was_click {
                    let hit = self.hit_test(bounds, cursor_pos);
                    return (
                        canvas::event::Status::Captured,
                        Some(GraphEvent::SelectNode(hit)),
                    );
                }
                (canvas::event::Status::Captured, None)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.dragging {
                    let delta = Vector::new(
                        (cursor_pos.x - state.last_cursor.x) / self.zoom,
                        (cursor_pos.y - state.last_cursor.y) / self.zoom,
                    );
                    if delta.x.abs() + delta.y.abs() > 1.5 {
                        state.drag_moved = true;
                    }
                    state.last_cursor = cursor_pos;
                    return (
                        canvas::event::Status::Captured,
                        Some(GraphEvent::Pan(delta)),
                    );
                }
                let hit = self.hit_test(bounds, cursor_pos);
                if hit != self.hovered {
                    return (
                        canvas::event::Status::Ignored,
                        Some(GraphEvent::HoverNode(hit)),
                    );
                }
                (canvas::event::Status::Ignored, None)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let scroll_y = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 30.0,
                };
                let factor = if scroll_y > 0.0 { 1.12 } else { 0.89 };
                (
                    canvas::event::Status::Captured,
                    Some(GraphEvent::Zoom {
                        factor,
                        cursor: cursor_pos,
                    }),
                )
            }
            _ => (canvas::event::Status::Ignored, None),
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), BG_CANVAS);
            if self.graph.nodes.is_empty() {
                frame.fill_text(Text {
                    content: "No graph loaded — click Sync in the left rail to scan & index this repository.".to_owned(),
                    position: Point::new(bounds.width * 0.5 - 230.0, bounds.height * 0.5),
                    color: TEXT_MUTED,
                    size: iced::Pixels(14.0),
                    ..Default::default()
                });
                return;
            }
            self.draw_edges(frame, bounds);
            self.draw_nodes(frame, bounds);
        });
        vec![geometry]
    }
}
