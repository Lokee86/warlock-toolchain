//! A directed diagram. The same layout and bounds drive drawing and picking.
use crate::{
    art,
    explorer::Action,
    graph_canvas::{constellation, short},
    model::PitlordFinding,
    network::{Network, Overlay},
    theme::{Skin, alpha},
};
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, mouse};
use std::collections::BTreeMap;

pub struct Diagram<'a> {
    pub graph: &'a Network,
    pub catalog: &'a crate::catalog::Catalog,
    pub impact: bool,
    pub selected: Option<usize>,
    pub skin: Skin,
    pub findings: &'a [PitlordFinding],
    pub overlay: Overlay,
    pub rows: Vec<(usize, Vec<usize>)>,
}

pub fn rows(g: &Network, impact: bool, columns: usize) -> Vec<(usize, Vec<usize>)> {
    let mut weight = vec![0; g.blocks.len()];
    for (&(a, b), link) in &g.links {
        weight[a] += link.count();
        weight[b] += link.count();
    }
    let mut ids: Vec<_> = (0..g.blocks.len())
        .filter(|&i| impact || g.links.is_empty() || weight[i] > 0)
        .collect();
    ids.sort_by_key(|&i| {
        (
            if impact { g.blocks[i].level } else { 0 },
            std::cmp::Reverse(weight[i]),
        )
    });
    ids.truncate(30);
    let mut ranks = BTreeMap::<usize, Vec<usize>>::new();
    for i in ids {
        ranks.entry(g.blocks[i].level).or_default().push(i);
    }
    let mut rows = Vec::new();
    for (level, mut ids) in ranks {
        ids.sort_by_key(|&i| (&g.blocks[i].name, i));
        for chunk in ids.chunks(columns) {
            rows.push((level, chunk.to_vec()));
        }
    }
    rows
}

fn label(f: &mut Frame, p: Point, s: impl Into<String>, size: f32, ink: Color) {
    f.fill_text(Text {
        content: s.into(),
        position: p,
        color: ink,
        size: size.into(),
        horizontal_alignment: alignment::Horizontal::Center,
        vertical_alignment: alignment::Vertical::Center,
        ..Default::default()
    });
}

// Rows can wrap. A connection across intervening cards needs a clear
// route around them so it cannot look like two unrelated, shorter edges.
fn outer_route(start: Point, end: Point, width: f32, d: f32) -> Path {
    let side = if start.x + end.x <= width { -1. } else { 1. };
    let lane = if side < 0. { 10. } else { width - 16. };
    let top = start.y + d * 16.;
    let bottom = end.y - d * 16.;
    let inward = lane - side * 10.;
    Path::new(|p| {
        p.move_to(start);
        p.quadratic_curve_to(
            Point::new(start.x, top),
            Point::new(start.x + side * 16., top),
        );
        p.line_to(Point::new(inward, top));
        p.quadratic_curve_to(Point::new(lane, top), Point::new(lane, top + d * 10.));
        p.line_to(Point::new(lane, bottom - d * 10.));
        p.quadratic_curve_to(Point::new(lane, bottom), Point::new(inward, bottom));
        p.line_to(Point::new(end.x + side * 16., bottom));
        p.quadratic_curve_to(Point::new(end.x, bottom), end);
    })
}

impl Diagram<'_> {
    pub fn height(&self) -> f32 {
        let step = if self.impact { 114 } else { 104 };
        (self.rows.len().max(1) * step + 22) as f32
    }
    fn boxes(&self, size: Size) -> BTreeMap<usize, Rectangle> {
        let mut result = BTreeMap::new();
        let step = (size.height - 18.) / self.rows.len().max(1) as f32;
        for (r, (_, members)) in self.rows.iter().enumerate() {
            let w = ((size.width - 38.) / members.len() as f32 - 16.).clamp(64., 187.);
            let space = (w + 36.).min((size.width - 30.) / members.len() as f32);
            for (col, &i) in members.iter().enumerate() {
                let x = size.width * 0.5 + (col as f32 + 0.5 - members.len() as f32 * 0.5) * space;
                let y = (r as f32 + 0.5) * step + 16.;
                result.insert(
                    i,
                    Rectangle::new(Point::new(x - w * 0.5, y - 30.), Size::new(w, 60.)),
                );
            }
        }
        result
    }
    fn edge(&self, f: &mut Frame, from: Rectangle, to: Rectangle, emphasis: bool, count: usize) {
        let c = self.skin.colors();
        let ink = if emphasis { c.gold } else { c.accent };
        let opacity = if emphasis {
            1.
        } else if self.selected.is_some() {
            0.09
        } else if self.graph.links.len() > 45 && !self.impact {
            0.13 + 0.045 * (count as f32).log2().min(8.)
        } else {
            0.64
        };
        let thickness = if emphasis {
            2.5
        } else {
            1.15 + (count as f32).log2().min(7.) * 0.17
        };
        let same = (from.y - to.y).abs() < 1.;
        let d = if from.y < to.y { 1. } else { -1. };
        let start = from.center() + Vector::new(0., d * 30.);
        let end = to.center() - Vector::new(0., if same { 30. } else { d * 30. });
        let drop = (end.y - start.y).abs() * 0.53;
        let ctrl = if same {
            Vector::new(0., -39.)
        } else {
            Vector::new(0., drop * d)
        };
        let step = (f.height() - 18.) / self.rows.len().max(1) as f32;
        let path = if (from.y - to.y).abs() > 1.5 * step {
            outer_route(start, end, f.width(), d)
        } else {
            Path::new(|p| {
                p.move_to(start);
                p.bezier_curve_to(
                    start + ctrl,
                    if same { end + ctrl } else { end - ctrl },
                    end,
                );
            })
        };
        f.stroke(
            &path,
            Stroke::default()
                .with_width(thickness + 4.)
                .with_color(alpha(ink, opacity * 0.08)),
        );
        f.stroke(
            &path,
            Stroke::default()
                .with_width(thickness)
                .with_color(alpha(ink, opacity)),
        );
        let head = if same { 1. } else { d };
        for side in [-1., 1.] {
            art::line(
                f,
                end,
                end + Vector::new(4. * side, -7. * head),
                alpha(ink, opacity),
                1.8,
            );
        }
    }

    fn block(&self, f: &mut Frame, i: usize, b: Rectangle) {
        let item = &self.graph.blocks[i];
        let active = self.selected == Some(i);
        let c = self.skin.colors();
        let tint = if active || (self.impact && item.level == 0) {
            c.gold
        } else {
            constellation(item.level, self.skin)
        };
        let shape = Path::rounded_rectangle(b.position(), b.size(), 7.into());
        f.fill(&shape, c.rail);
        f.fill(&shape, alpha(tint, if active { 0.17 } else { 0.055 }));
        f.stroke(
            &shape,
            Stroke::default()
                .with_width(if active { 2. } else { 1. })
                .with_color(alpha(tint, 0.85)),
        );
        let mid = b.center();
        art::diamond(f, Point::new(b.x + 1., mid.y), 4., tint);
        let limit = ((b.width - 12.) / 7.1) as usize;
        let single = self.impact && item.level > 0 && item.members.len() == 1;
        let title: &str = if single {
            &self.catalog.nodes[item.members[0]].name
        } else if self.impact {
            &item.name
        } else {
            item.name.rsplit('/').next().unwrap_or(&item.name)
        };
        label(
            f,
            mid - Vector::new(0., 10.),
            short(title, limit),
            13.,
            c.text,
        );
        let n = item.members.len();
        let details = if self.impact && item.level == 0 {
            "CHANGE".into()
        } else if item.uncertain > 0 {
            format!("{n} · {} to check", item.uncertain)
        } else if single {
            short(&item.name, limit)
        } else if n == 1 {
            "1 symbol".into()
        } else {
            format!("{n} symbols")
        };
        label(f, mid + Vector::new(0., 11.), details, 11., tint);
        self.issue_badge(f, b, item);
    }

    fn issue_badge(&self, f: &mut Frame, b: Rectangle, item: &crate::network::Block) {
        let c = self.skin.colors();
        if self.overlay != Overlay::Off && !item.findings.is_empty() {
            let high = item
                .findings
                .iter()
                .any(|&idx| crate::views::severity_class(&self.findings[idx].severity) == "high");
            let color = if high { c.error } else { c.warn };
            let p = Point::new(b.x + b.width - 13., b.y);
            let pill =
                Path::rounded_rectangle(p - Vector::new(17., 9.), Size::new(34., 18.), 6.into());
            f.fill(&pill, c.rail);
            f.stroke(&pill, Stroke::default().with_width(1.).with_color(color));
            label(f, p, item.findings.len().to_string(), 11., color);
        }
    }

    fn pick(&self, b: Rectangle, cursor: mouse::Cursor) -> Option<usize> {
        let p = cursor.position_in(b)?;
        self.boxes(b.size())
            .into_iter()
            .find_map(|(i, rect)| rect.contains(p).then_some(i))
    }
}

impl canvas::Program<Action> for Diagram<'_> {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        b: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, b.size());
        let c = self.skin.colors();
        let boxes = self.boxes(b.size());
        let hovered = self.pick(b, cursor);
        let focus = hovered.or(self.selected);
        for (&(a, b), link) in &self.graph.links {
            if let (Some(&left), Some(&right)) = (boxes.get(&a), boxes.get(&b)) {
                self.edge(
                    &mut f,
                    left,
                    right,
                    focus == Some(a) || focus == Some(b),
                    link.count(),
                );
            }
        }
        let mut previous = None;
        for &(level, ref row) in &self.rows {
            if self.impact && previous != Some(level) {
                previous = Some(level);
                let rect = boxes[&row[0]];
                let name = match level {
                    0 => "Selected function".into(),
                    1 => "Direct effects".into(),
                    n => format!("Downstream · {n} hops"),
                };
                // Keep the label midway between the two horizontal lanes.
                let step = (b.height - 18.) / self.rows.len() as f32;
                let mid = Point::new(86., rect.center().y - step * 0.5);
                let backing = Path::rounded_rectangle(
                    mid - Vector::new(61., 8.),
                    Size::new(122., 16.),
                    5.into(),
                );
                f.fill(&backing, c.rail);
                label(&mut f, mid, name, 11., c.muted);
            }
            for i in row {
                self.block(&mut f, *i, boxes[i]);
            }
        }
        vec![f.into_geometry()]
    }
    fn update(
        &self,
        _: &mut (),
        event: Event,
        b: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Action>) {
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) && cursor.is_over(b)
        {
            return (
                canvas::event::Status::Captured,
                Some(Action::Select(self.pick(b, cursor))),
            );
        }
        (canvas::event::Status::Ignored, None)
    }
    fn mouse_interaction(&self, _: &(), b: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.pick(b, cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}
