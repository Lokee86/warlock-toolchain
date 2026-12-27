//! Architecture and change effects are layers of the orbiting star map.
//! Every projected point refers to a real territory or an indexed symbol.
use crate::{
    art::{circle, diamond, line, star},
    camera::{light, magnification},
    graph_canvas::{GraphCanvas, constellation, depth_alpha, short},
    labels::{number, quantity},
    model::GraphData,
    network::{Block, Network, Overlay},
    theme::{Colors, Skin, alpha},
};
use iced::widget::canvas::{Frame, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Size, Vector, alignment};
use std::collections::{HashMap, HashSet};

pub struct Layer<'a> {
    pub network: &'a Network,
    pub impact: bool,
    pub regional: bool,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
}

#[derive(Clone, Copy)]
struct Spot {
    p: Point,
    world: [f32; 3],
    depth: f32,
    radius: f32,
    ink: Color,
    active: bool,
}

struct Caption {
    id: usize,
    rect: Rectangle,
    name: String,
    badge: Option<(String, Color)>,
}

struct Scene {
    spots: Vec<Option<Spot>>,
    captions: Vec<Caption>,
    regions: HashMap<String, Spot>,
    // The camera can enter a cluster and pass its centre while some
    // members still project. Retain their colour without drawing a fake hub.
    clipped: HashMap<String, Color>,
}

pub fn effect_color(c: Colors, level: usize) -> Color {
    match level {
        0 => c.gold,
        1 => c.error,
        _ => c.ok,
    }
}

// Abbreviate a repeated package prefix only on the sky. The panel and
// hover text retain the full name and selected paths stay unambiguous.
pub(crate) fn region_title(name: &str, graph: &GraphData) -> String {
    let leaf = name.rsplit('/').next().unwrap_or(name);
    if name.contains('/')
        && let Some((prefix, tail)) = leaf.split_once('-')
    {
        let common = format!("{prefix}-");
        if graph
            .territories
            .iter()
            .filter(|t| t.name.rsplit('/').next().unwrap_or("").starts_with(&common))
            .take(4)
            .count()
            >= 4
        {
            return short(tail, 21);
        }
    }
    short(leaf, 21)
}

fn title(block: &Block, graph: &GraphData, impact: bool, regional: bool) -> String {
    if regional {
        let count = block.members.len() - usize::from(block.level == 0);
        return format!(
            "{} · {} affected",
            region_title(&block.name, graph),
            number(count)
        );
    }
    if !impact {
        return region_title(&block.name, graph);
    }
    if block.members.len() == 1 {
        return short(&graph.nodes[block.members[0]].name, 24);
    }
    format!(
        "{} · {}",
        short(&block.name, 18),
        quantity(block.members.len(), "symbol")
    )
}

pub(crate) fn hover_counts(
    block: &Block,
    impact: bool,
    regional: bool,
    overlay: Overlay,
) -> (String, Option<String>) {
    let size = block.members.len();
    let summary = if !impact {
        quantity(size, "node")
    } else if regional {
        let affected = size - usize::from(block.level == 0);
        format!(
            "{} direct · {} downstream",
            number(block.direct),
            number(affected - block.direct)
        )
    } else if block.level == 0 {
        "Change target".to_owned()
    } else {
        format!(
            "{} · {} from target",
            quantity(size, "symbol"),
            quantity(block.level, "hop")
        )
    };
    let findings = (!block.findings.is_empty()).then(|| {
        quantity(
            block.findings.len(),
            if overlay == Overlay::Blast {
                "blast radius finding"
            } else {
                "existing Pitlord finding"
            },
        )
    });
    (summary, findings)
}

fn badge(map: &GraphCanvas<'_>, b: &Block) -> Option<(String, Color)> {
    if b.findings.is_empty() {
        return None;
    }
    let high = b
        .findings
        .iter()
        .any(|&i| crate::views::severity_class(&map.findings[i].severity) == "high");
    let c = map.skin.colors();
    Some((
        number(b.findings.len()),
        if high { c.error } else { c.warn },
    ))
}

impl Layer<'_> {
    fn adjacent(&self, i: usize) -> bool {
        self.selected.is_none_or(|k| {
            k == i
                || self.network.links.contains_key(&(k, i))
                || self.network.links.contains_key(&(i, k))
        })
    }

    fn scene(&self, map: &GraphCanvas<'_>, b: Rectangle) -> Scene {
        let mut regions = HashMap::new();
        let mut clipped = HashMap::new();
        let target = self
            .network
            .blocks
            .first()
            .filter(|_| self.impact)
            .map(|root| &map.graph.nodes[root.members[0]].cluster);
        for (h, t) in map.graph.territories.iter().enumerate() {
            if map.finder.filters.members(map.graph, h).is_empty() && target != Some(&t.name) {
                continue;
            }
            if let Some(p) = map.camera.project(t.cx, t.cy, t.cz, b) {
                regions.insert(
                    t.name.clone(),
                    Spot {
                        world: [t.cx, t.cy, t.cz],
                        p: p.screen,
                        depth: p.depth,
                        radius: (p.scale * t.radius).max(5.),
                        ink: constellation(h, map.skin),
                        active: false,
                    },
                );
            } else if map
                .camera
                .visible_radius([t.cx, t.cy, t.cz], t.radius, b)
                .is_some()
            {
                clipped.insert(t.name.clone(), constellation(h, map.skin));
            }
        }
        let mut spots = Vec::with_capacity(self.network.blocks.len());
        for (i, block) in self.network.blocks.iter().enumerate() {
            let spot = if self.regional {
                regions.get_mut(&block.name).map(|r| {
                    r.active = true;
                    r.ink = effect_color(map.skin.colors(), block.level);
                    *r
                })
            } else if self.impact {
                let n = &map.graph.nodes[block.members[0]];
                if let Some(r) = regions.get_mut(&n.cluster) {
                    r.active = true;
                }
                map.camera.project(n.x, n.y, n.z, b).map(|p| Spot {
                    world: [n.x, n.y, n.z],
                    p: p.screen,
                    depth: p.depth,
                    radius: if i == 0 {
                        10.
                    } else {
                        (5. + (block.members.len() as f32).log2().min(6.))
                            * magnification(p.depth).clamp(0.8, 1.2)
                    },
                    ink: effect_color(map.skin.colors(), block.level),
                    active: self.adjacent(i),
                })
            } else {
                regions.get_mut(&block.name).map(|r| {
                    let lit = if map.overlay == Overlay::Blast {
                        !block.findings.is_empty()
                    } else {
                        block.connections > 0
                            || self.network.links.is_empty()
                            || !block.findings.is_empty()
                    };
                    r.active = self.adjacent(i)
                        && (lit || self.selected.is_some() || self.hovered == Some(i));
                    *r
                })
            };
            spots.push(spot);
        }
        let mut scene = Scene {
            spots,
            regions,
            clipped,
            captions: vec![],
        };
        self.place_labels(map, b, &mut scene);
        scene
    }

    fn place_labels(&self, map: &GraphCanvas<'_>, b: Rectangle, scene: &mut Scene) {
        let mut ids: Vec<_> = scene
            .spots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                s.filter(|s| (s.active || self.hovered == Some(i)) && b.contains(s.p))
                    .map(|_| i)
            })
            .collect();
        ids.sort_by_key(|&i| {
            let block = &self.network.blocks[i];
            (
                self.selected != Some(i),
                self.impact && i != 0,
                block.level,
                block.findings.is_empty(),
                std::cmp::Reverse(block.members.len()),
                std::cmp::Reverse(block.connections),
            )
        });
        let max = ((b.width * b.height / 21000.) as usize).clamp(10, 65);
        let mut occupied: Vec<Rectangle> = ids
            .iter()
            .take(max)
            .map(|&i| {
                let spot = scene.spots[i].unwrap();
                let r = (spot.radius * 0.65).clamp(6., 58.);
                Rectangle::new(spot.p - Vector::new(r, r), Size::new(r * 2., r * 2.))
            })
            .collect();
        map.reserve_pin(b, &mut occupied);
        for i in ids {
            if scene.captions.len() >= max {
                break;
            }
            let spot = scene.spots[i].unwrap();
            let block = &self.network.blocks[i];
            let name = title(block, map.graph, self.impact, self.regional);
            let badge = badge(map, block);
            let width = label_width(&name, map.skin)
                + badge
                    .as_ref()
                    .map_or(0., |(s, _)| 15. + 7. * s.len() as f32);
            if let Some(rect) = slot(spot, width, b, &occupied) {
                occupied.push(rect);
                scene.captions.push(Caption {
                    id: i,
                    rect,
                    name,
                    badge,
                });
            }
        }
    }

    pub fn hit(&self, map: &GraphCanvas<'_>, cursor: Point, b: Rectangle) -> Option<usize> {
        let scene = self.scene(map, b);
        if let Some(c) = scene.captions.iter().find(|c| c.rect.contains(cursor)) {
            return Some(c.id);
        }
        scene
            .spots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let s = s.as_ref()?;
                let d = cursor.distance(s.p);
                (d <= s.radius.max(11.)).then_some((i, d, s.depth))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(i, ..)| i)
    }

    pub fn paint(&self, map: &GraphCanvas<'_>, f: &mut Frame, b: Rectangle) {
        let scene = self.scene(map, b);
        let mut regions: Vec<_> = map
            .graph
            .territories
            .iter()
            .filter_map(|t| scene.regions.get(&t.name))
            .collect();
        regions.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        for &r in regions {
            region(f, r, self.impact, map.skin);
        }
        let mut stars = map.project_nodes(b);
        if !self.impact {
            map.edges(f, &stars);
        }
        stars.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth));
        for &(i, p) in &stars {
            let n = &map.graph.nodes[i];
            if let Some(s) = scene.regions.get(&n.cluster) {
                starlight(f, p, s.ink, s.active, n.degree, self.impact, map.skin);
            } else if let Some(&ink) = scene.clipped.get(&n.cluster) {
                starlight(f, p, ink, true, n.degree, self.impact, map.skin);
            }
        }
        self.routes(f, &scene, map);
        self.highlights(map, f, &scene);
        for caption in &scene.captions {
            let s = scene.spots[caption.id].unwrap();
            caption.draw(f, s, map.skin, self.selected == Some(caption.id));
        }
    }

    fn highlights(&self, map: &GraphCanvas<'_>, f: &mut Frame, scene: &Scene) {
        let c = map.skin.colors();
        for (i, spot) in scene.spots.iter().enumerate() {
            let Some(s) = *spot else {
                continue;
            };
            let focused = self.selected == Some(i) || self.hovered == Some(i);
            let blast =
                map.overlay == Overlay::Blast && !self.network.blocks[i].findings.is_empty();
            if blast || focused {
                let ink = if focused { c.gold } else { c.error };
                beacon(f, s, ink);
            }
            if self.impact || (s.active && self.network.blocks[i].connections > 0) {
                let mut point = s;
                if self.regional {
                    point.radius = if i == 0 { 10. } else { 7. };
                }
                sun(f, point, self.impact, i == 0 && self.impact, map.skin);
            }
        }
    }

    fn routes(&self, f: &mut Frame, scene: &Scene, map: &GraphCanvas<'_>) {
        let c = map.skin.colors();
        let focus = self.selected.or(self.hovered);
        let mut routes: Vec<_> = self
            .network
            .links
            .iter()
            .filter_map(|(&(a, b), l)| {
                let (s, t) = (scene.spots[a]?, scene.spots[b]?);
                let near = focus.is_none_or(|k| k == a || k == b);
                if !near && !self.impact
                    || (!self.impact && map.overlay == Overlay::Blast && !s.active && !t.active)
                {
                    return None;
                }
                Some((a, b, s, t, near, l.count()))
            })
            .collect();
        routes.sort_by_key(|&(a, _, _, _, near, count)| {
            (
                !near,
                self.network.blocks[a].level,
                std::cmp::Reverse(count),
            )
        });
        if !self.impact && focus.is_none() && map.overlay != Overlay::Blast {
            let mut sources = HashSet::new();
            routes.retain(|&(from, ..)| sources.insert(from));
        }
        for (a, _, s, t, near, count) in routes.into_iter().take(320).rev() {
            let ink = if self.impact {
                t.ink
            } else if focus == Some(a) {
                c.gold
            } else if focus.is_some() {
                c.ok
            } else {
                s.ink
            };
            let opacity = route_opacity(
                map,
                (s.depth + t.depth) * 0.5,
                near,
                focus.is_some() || self.impact,
            );
            arc(
                f,
                map,
                s,
                t,
                alpha(ink, opacity),
                count,
                self.impact && !self.regional,
            );
        }
    }
}

fn route_opacity(map: &GraphCanvas<'_>, depth: f32, near: bool, focused: bool) -> f32 {
    match map.skin {
        Skin::Parchment if !near => 0.22,
        Skin::Parchment if focused => 1.,
        Skin::Parchment => depth_alpha(map.skin, depth),
        _ if !near => 0.10,
        _ if focused => 0.92,
        _ => 0.52 * (map.camera.distance / 300.).clamp(0.45, 1.) * light(depth),
    }
}

fn region(f: &mut Frame, s: Spot, impact: bool, skin: Skin) {
    let (p, r) = (s.p, s.radius);
    if r > f.width().max(f.height()) * 2. {
        return;
    }
    let k = if s.active {
        1.
    } else if impact {
        0.21
    } else {
        0.32
    };
    let dim = if s.active && impact {
        1.
    } else {
        depth_alpha(skin, s.depth)
    };
    crate::art::sphere(f, p, r, s.ink, k * dim, skin);
    if s.active && impact {
        circle(f, p, r + 6., alpha(s.ink, 0.48), 1.4);
    }
}

fn starlight(
    f: &mut Frame,
    point: crate::camera::ProjectedPoint,
    ink: Color,
    active: bool,
    degree: usize,
    impact: bool,
    skin: Skin,
) {
    let p = point.screen;
    if skin == Skin::Parchment {
        let ink = alpha(
            ink,
            depth_alpha(skin, point.depth)
                * match (active, impact) {
                    (false, true) => 0.18,
                    (false, false) => 0.48,
                    (true, true) => 0.82,
                    _ => 1.,
                },
        );
        let size = if impact { 1. } else { 1.25 } + degree.min(10) as f32 * 0.09;
        let r = (magnification(point.depth) * size).max(if impact { 1.25 } else { 1.5 });
        if degree >= 5 {
            star(f, p, r * 2.3, ink);
        }
        f.fill(&Path::circle(p, r), ink);
        return;
    }
    let k = light(point.depth)
        * match (active, impact) {
            (false, true) => 0.10,
            (false, false) => 0.25,
            (true, true) => 0.31,
            _ => 0.95,
        };
    let r = magnification(point.depth)
        * if impact {
            0.9 + (degree.min(10) as f32) * 0.07
        } else {
            0.94 + (degree.min(10) as f32) * 0.10
        };
    f.fill(&Path::circle(p, r * 2.6), alpha(ink, k * 0.092));
    if degree >= 5 {
        star(f, p, r * 2.5, alpha(ink, k * 0.84));
    }
    f.fill(&Path::circle(p, r), alpha(ink, k));
    if degree >= 5 {
        f.fill(&Path::circle(p, r * 0.45), alpha(Color::WHITE, k));
    }
}

fn beacon(f: &mut Frame, s: Spot, ink: Color) {
    if s.radius > f.width().max(f.height()) * 2. {
        return;
    }
    for (offset, a) in [(1., 0.98), (6., 0.44), (11., 0.19)] {
        circle(f, s.p, s.radius + offset, alpha(ink, a), 1.6);
    }
    for i in 0..4 {
        let a = std::f32::consts::FRAC_PI_2 * i as f32;
        star(
            f,
            s.p + Vector::new(a.sin(), a.cos()) * (s.radius + 6.),
            5.,
            ink,
        );
    }
}

fn sun(f: &mut Frame, s: Spot, impact: bool, seed: bool, skin: Skin) {
    let c = skin.colors();
    let r = if impact {
        s.radius
    } else {
        3.8 * magnification(s.depth)
    };
    let k = if !s.active {
        0.45
    } else if impact {
        1.
    } else {
        depth_alpha(skin, s.depth)
    };
    let ink = s.ink;
    for step in 1..=7 {
        f.fill(
            &Path::circle(s.p, r * (1. + 0.33 * step as f32)),
            alpha(ink, 0.046 * k),
        );
    }
    if seed {
        for (extra, a) in [(6., 0.95), (12., 0.5), (22., 0.23), (37., 0.12)] {
            circle(f, s.p, r + extra, alpha(ink, a), 1.3);
        }
    }
    if impact {
        f.fill(&Path::circle(s.p, r), c.bg);
        circle(f, s.p, r, alpha(ink, k), 1.25);
    }
    star(f, s.p, r * 1.6, alpha(ink, k));
    f.fill(&Path::circle(s.p, r * 0.42), alpha(ink, k));
    f.fill(&Path::circle(s.p, r * 0.22), alpha(Color::WHITE, k));
}

/// Bend in world space so an arc turns with its endpoints. The cross
/// product with a fixed axis reverses for the reciprocal dependency.
fn route_control(camera: &crate::camera::Camera3D, b: Rectangle, s: Spot, t: Spot) -> Point {
    let [x, y, z] = s.world;
    let [dx, dy, dz] = [t.world[0] - x, t.world[1] - y, t.world[2] - z];
    let [u, v, w] = if dz.abs() > dx.abs().max(dy.abs()) {
        [dz, 0., -dx]
    } else {
        [dy, -dx, 0.]
    };
    let mid = s.p + (t.p - s.p) * 0.5;
    let chord = t.p - s.p;
    let length = s.p.distance(t.p);
    let normal = Vector::new(-chord.y, chord.x) * (1. / length);
    let offset = camera
        .project(
            x + dx * 0.5 + u * 0.17,
            y + dy * 0.5 + v * 0.17,
            z + dz * 0.5 + w * 0.17,
            b,
        )
        .map(|p| {
            let v = p.screen - mid;
            v.x * normal.x + v.y * normal.y
        })
        .unwrap_or(0.);
    // Keep arrow lanes distinct when the curve turns edge-on.
    let bend = offset
        .abs()
        .clamp((length * 0.04).min(6.), (length * 0.35).min(80.));
    mid + normal * bend.copysign(offset)
}

fn arc(
    f: &mut Frame,
    map: &GraphCanvas<'_>,
    s: Spot,
    t: Spot,
    ink: Color,
    count: usize,
    impact: bool,
) {
    let length = s.p.distance(t.p);
    if length < 5. {
        return;
    }
    let unit = (t.p - s.p) * (1. / length);

    let trim = |r: f32| {
        if impact {
            r.min(length * 0.27)
        } else {
            (r * 0.65).min(length * 0.32)
        }
    };
    let from = s.p + unit * trim(s.radius);
    let to = t.p - unit * trim(t.radius);
    let control = route_control(map.camera, Rectangle::with_size(f.size()), s, t);
    let path = Path::new(|p| {
        p.move_to(from);
        p.quadratic_curve_to(control, to);
    });
    let w = if impact {
        1.85
    } else {
        1. + 0.12 * (count as f32).log2().min(6.)
    };
    // On paper a pale keyline separates crossing routes from stars.
    let (w, under) = if map.skin == Skin::Parchment {
        (w + 0.8, alpha(map.skin.colors().bg, ink.a * 0.86))
    } else {
        (w, alpha(ink, ink.a * 0.10))
    };
    for (width, color) in [(w + 4., under), (w, ink)] {
        f.stroke(&path, Stroke::default().with_width(width).with_color(color));
    }
    let dir = (to - control) * (1. / to.distance(control));
    let size = if map.skin == Skin::Parchment { 1.3 } else { 1. };
    let head = to - dir * (6. * size);
    let wing = Vector::new(-dir.y, dir.x) * (3.2 * size);
    for end in [head + wing, head - wing] {
        line(f, to, end, ink, 1.6 * size);
    }
}

fn label_width(name: &str, skin: Skin) -> f32 {
    let n = name.chars().count() as f32;
    if skin == Skin::Parchment {
        n * 7.9 + 18.
    } else {
        n * 7.1 + 14.
    }
}
fn slot(s: Spot, w: f32, b: Rectangle, used: &[Rectangle]) -> Option<Rectangle> {
    let dy = s.radius + 13.;
    let dx = s.radius + w / 2. + 5.;
    let sign = if s.p.y > b.center_y() { 1. } else { -1. };
    [
        (0., dy * sign),
        (0., -dy * sign),
        (dx, 0.),
        (-dx, 0.),
        (dx * 0.78, dy * sign * 0.78),
        (-dx * 0.78, dy * sign * 0.78),
        (dx * 0.78, -dy * sign * 0.78),
        (-dx * 0.78, -dy * sign * 0.78),
        (0., dy * sign + 21. * sign),
        (0., -dy * sign - 21. * sign),
    ]
    .into_iter()
    .map(|(x, y)| Rectangle::new(s.p + Vector::new(x - w / 2., y - 10.), Size::new(w, 20.)))
    .find(|r| {
        b.contains(r.position())
            && r.x + w < b.width
            && r.y + 20. < b.height
            && !used.iter().any(|o| o.intersects(r))
    })
}

fn lettering(f: &mut Frame, p: Point, label: &str, ink: Color, skin: Skin, size: f32) {
    let bg = skin.colors().bg;
    for (x, y) in [(0., 1.), (0., 0.)] {
        f.fill_text(Text {
            content: label.to_owned(),
            position: p + Vector::new(x, y),
            color: if x == 0. && y == 0. { ink } else { bg },
            size: size.into(),
            font: skin.map_font(),
            horizontal_alignment: alignment::Horizontal::Center,
            vertical_alignment: alignment::Vertical::Center,
            ..Default::default()
        });
    }
}

impl Caption {
    fn draw(&self, f: &mut Frame, s: Spot, skin: Skin, focused: bool) {
        let c = skin.colors();
        let ink = if focused { c.gold } else { s.ink };
        let p = self.rect.center();
        let w = label_width(&self.name, skin);
        let name = Point::new(self.rect.x + w / 2., p.y);
        let end = Point::new(
            s.p.x.clamp(self.rect.x, self.rect.x + self.rect.width),
            s.p.y.clamp(self.rect.y, self.rect.y + self.rect.height),
        );
        if s.p.distance(end) > s.radius + 4. {
            let dir = (end - s.p) * (1. / s.p.distance(end));
            line(f, s.p + dir * s.radius, end, alpha(ink, 0.6), 1.);
        }
        let back = Path::rounded_rectangle(self.rect.position(), self.rect.size(), 10.into());
        if skin == Skin::Parchment {
            f.fill(&back, c.panel);
            f.stroke(
                &back,
                Stroke::default()
                    .with_color(alpha(ink, 0.43))
                    .with_width(1.),
            );
        } else {
            f.fill(&back, alpha(c.bg, 0.90));
        }
        lettering(f, name, &self.name, ink, skin, 13.);
        if let Some((label, color)) = &self.badge {
            let x = self.rect.x + w;
            diamond(f, Point::new(x, p.y), 3.5, *color);
            lettering(
                f,
                Point::new(x + 7. + label.len() as f32 * 3.5, p.y),
                label,
                *color,
                skin,
                12.,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_distinguishes_members_dependents_and_file_findings() {
        let block = Block {
            members: vec![0, 1, 2, 3],
            direct: 1,
            findings: vec![4],
            ..Default::default()
        };
        let (label, findings) = hover_counts(&block, true, true, Overlay::Findings);
        assert_eq!(label, "1 direct · 2 downstream");
        assert_eq!(findings.as_deref(), Some("1 existing Pitlord finding"));
        let (label, findings) = hover_counts(&block, false, false, Overlay::Blast);
        assert_eq!(label, "4 nodes");
        assert_eq!(findings.as_deref(), Some("1 blast radius finding"));
    }
    use crate::{
        camera::Camera3D,
        model::{self, DisplaySettings},
        network::{self, Lens, Scenario},
        theme::Skin,
    };
    use iced::widget::canvas::Cache;

    #[test]
    fn a_clipped_region_centre_keeps_visible_members() {
        let mut graph = model::test_graph(&serde_json::json!({"nodes":[
            {"node_id":10,"name":"run","path":"crates/core/src/lib.rs"}
        ]}));
        let t = &mut graph.territories[0];
        t.cz -= 10.;
        t.radius = 12.;
        let camera = Camera3D {
            target: [t.cx, t.cy, t.cz],
            distance: 0.5,
            yaw: 0.,
            pitch: 0.,
            ..Default::default()
        };
        let architecture = network::architecture(&graph.catalog, Lens::Calls);
        let map = GraphCanvas {
            layer: Some(Layer {
                network: &architecture,
                impact: false,
                regional: false,
                selected: None,
                hovered: None,
            }),
            skin: Skin::Warlock,
            overlay: Overlay::Off,
            findings: &[],
            graph: &graph,
            selected: None,
            hovered: None,
            impacted: &HashSet::new(),
            traced: &[],
            finder: &Default::default(),
            camera: &camera,
            display: &DisplaySettings::default(),
            cache: &Cache::default(),
        };
        let bounds = Rectangle::with_size(Size::new(900., 680.));
        let scene = map.layer.as_ref().unwrap().scene(&map, bounds);
        assert!(scene.regions.is_empty());
        let stars = map.project_nodes(bounds);
        assert_eq!(stars.len(), 1);
        assert!(scene.clipped.contains_key(&graph.nodes[stars[0].0].cluster));
    }

    #[test]
    fn region_and_impact_picking_share_projected_positions_after_orbit() {
        let graph = model::test_graph(&serde_json::json!({
            "nodes":[{"node_id":10,"name":"run","path":"crates/core/src/lib.rs"},
                     {"node_id":42,"name":"main","path":"crates/ui/src/main.rs"}],
            "edges":[{"source_node_id":42,"target_node_id":10,"relation":"calls"}]
        }));
        let architecture = network::architecture(&graph.catalog, Lens::Calls);
        let effects =
            network::effects(&graph.catalog, 0, &Scenario::default(), &Default::default());
        let regions = network::affected_regions(&graph.catalog, &effects);
        let b = Rectangle::new(Point::ORIGIN, Size::new(900., 680.));
        let mut camera = Camera3D::default();
        camera.orbit(29., 48.);
        camera.pan(12., 6.);
        let mut map = GraphCanvas {
            layer: None,
            skin: Skin::Warlock,
            overlay: Overlay::Off,
            findings: &[],
            graph: &graph,
            selected: None,
            hovered: None,
            impacted: &HashSet::new(),
            traced: &[],
            finder: &Default::default(),
            camera: &camera,
            display: &DisplaySettings::default(),
            cache: &Cache::default(),
        };
        let t = graph
            .territories
            .iter()
            .find(|t| t.name == "crates/ui")
            .unwrap();
        let p = camera.project(t.cx, t.cy, t.cz, b).unwrap().screen;
        for (network, impact, regional) in [
            (&architecture, false, false),
            (&regions, true, true),
            (&effects, true, false),
        ] {
            map.layer = Some(Layer {
                network,
                impact,
                regional,
                selected: None,
                hovered: None,
            });
            let layer = map.layer.as_ref().unwrap();
            let scene = layer.scene(&map, b);
            assert_eq!(scene.spots[1].unwrap().p, p);
            assert_eq!(layer.hit(&map, p, b), Some(1));
            assert_eq!(scene.captions.len(), 2);
            for c in scene.captions {
                assert_eq!(layer.hit(&map, c.rect.center(), b), Some(c.id));
            }
        }
    }
}
