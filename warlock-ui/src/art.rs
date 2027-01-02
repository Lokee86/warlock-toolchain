//! Embedded illustrations and scalable line art for the navigation and map.
use std::sync::LazyLock;

use crate::{
    Message,
    model::ViewTab,
    theme::{Skin, alpha, colors},
};
use iced::widget::{
    canvas::{Frame, Path, Stroke},
    container, image, row, rule, svg,
};
use iced::{Alignment, Color, Element, Length, Point, Vector};

pub fn portrait(skin: Skin) -> image::Handle {
    static WARLOCK: LazyLock<image::Handle> = LazyLock::new(|| {
        image::Handle::from_bytes(include_bytes!("../assets/warlock.jpg").as_slice())
    });
    static TIDE: LazyLock<image::Handle> = LazyLock::new(|| {
        image::Handle::from_bytes(include_bytes!("../assets/tide.jpg").as_slice())
    });
    static PARCHMENT: LazyLock<image::Handle> = LazyLock::new(|| {
        image::Handle::from_bytes(include_bytes!("../assets/parchment.jpg").as_slice())
    });
    match skin {
        Skin::Warlock => WARLOCK.clone(),
        Skin::Tide => TIDE.clone(),
        Skin::Parchment => PARCHMENT.clone(),
    }
}

pub static SKY: LazyLock<image::Handle> =
    LazyLock::new(|| image::Handle::from_bytes(include_bytes!("../assets/veil.jpg").as_slice()));

pub fn finding_key<'a>() -> Element<'a, Message> {
    let gem = svg::Handle::from_memory(br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><path d="M5 0L10 5L5 10L0 5Z"/></svg>"#.as_slice());
    svg(gem).width(10).height(10).style(gold).into()
}

pub fn rule<'a>() -> Element<'a, Message> {
    let bar = || {
        container(rule::horizontal(1).style(|t| rule::Style {
            color: alpha(colors(t).gold, 0.48),
            radius: 0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        }))
        .width(Length::Fill)
        .center_y(14)
    };
    let gem = svg::Handle::from_memory(br#"<svg xmlns="http://www.w3.org/2000/svg" width="34" height="14">
        <path d="M17 0L18.5 5.5 24 7 18.5 8.5 17 14 15.5 8.5 10 7 15.5 5.5Z M5 5L7 7 5 9 3 7Z M29 5L31 7 29 9 27 7Z"/>
        </svg>"#.as_slice());
    row![bar(), svg(gem).width(34).height(14).style(gold), bar()]
        .align_y(Alignment::Center)
        .into()
}

fn gold(theme: &iced::Theme, _: svg::Status) -> svg::Style {
    svg::Style {
        color: Some(colors(theme).gold),
    }
}

pub fn icon<'a>(tab: ViewTab) -> Element<'a, Message> {
    let path = match tab {
        ViewTab::Graph => "M10 1L12 8 19 10 12 12 10 19 8 12 1 10 8 8Z M10 8V12M8 10H12",
        ViewTab::Territories => "M2 5L7 2 13 5 18 2V15L13 18 7 15 2 18Z M7 2V15M13 5V18",
        ViewTab::Symbols => "M10 1L17 7 14 16 10 19 6 16 3 7Z M3 7H17M10 1L7 7 10 19 13 7Z",
        ViewTab::Source => "M6 6L2 10 6 14 M14 6L18 10 14 14 M12 3L8 17",
        ViewTab::Pitlord => "M2 5L10 2 18 5 17 12 14 16 10 19 6 16 3 12Z M10 6V11 M10 14V14.5",
        ViewTab::Archivist => "M2 4H6L10 6 14 4H18V15H14L10 17 6 15H2Z M10 6V17",
        ViewTab::Decisions => {
            "M5 5H3V2H16L17 4V14H14V17L12 18H5V3 M14 14H3V16L5 18 M8 6H14 M8 10H12"
        }
        ViewTab::Status => "M1 10H5L8 4 12 16 15 10H19",
    };
    let data = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
        <path d="{path}" fill="none" stroke="black" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>
        </svg>"#
    );
    svg(svg::Handle::from_memory(data.into_bytes()))
        .width(20)
        .height(20)
        .style(gold)
        .into()
}

pub fn line(f: &mut Frame, a: Point, b: Point, c: Color, w: f32) {
    f.stroke(
        &Path::line(a, b),
        Stroke::default().with_color(c).with_width(w),
    );
}
pub fn circle(f: &mut Frame, p: Point, r: f32, c: Color, w: f32) {
    f.stroke(
        &Path::circle(p, r),
        Stroke::default().with_color(c).with_width(w),
    );
}
fn jewel(f: &mut Frame, p: Point, r: f32, waist: f32, c: Color) {
    let path = Path::new(|b| {
        b.move_to(p - Vector::new(0., r));
        for i in 1..8 {
            let a = i as f32 * std::f32::consts::FRAC_PI_4;
            let s = if i % 2 == 0 { r } else { r * waist };
            b.line_to(p + Vector::new(a.sin() * s, -a.cos() * s));
        }
        b.close();
    });
    f.fill(&path, c);
}
pub fn diamond(f: &mut Frame, p: Point, r: f32, c: Color) {
    jewel(f, p, r, 0.7, c);
}
pub fn star(f: &mut Frame, p: Point, r: f32, c: Color) {
    jewel(f, p, r, 0.27, c);
}

/// Shared illuminated boundary for a territory in all three views.
pub fn sphere(f: &mut Frame, p: Point, r: f32, ink: Color, k: f32, skin: Skin) {
    use iced::widget::canvas::{Gradient, Style, gradient::Linear};
    if r < 6. || r > f.width().max(f.height()) {
        return;
    }
    let axis = Vector::new(0.6 * r, 0.8 * r);
    let shade = Linear::new(p - axis, p + axis)
        .add_stop(0.0, alpha(ink, k * 0.33))
        .add_stop(0.16, alpha(ink, k * 0.12))
        .add_stop(0.48, alpha(ink, k * 0.048))
        .add_stop(0.85, alpha(ink, k * 0.018))
        .add_stop(1.0, alpha(ink, k * 0.17));
    let boundary = Path::circle(p, r);
    f.fill(&boundary, shade);
    if skin == Skin::Parchment {
        // A continuous ink rim stays visible on the lit side of the sphere.
        circle(f, p, r, alpha(ink, k * 0.94), 1.65);
        if r > 22. {
            circle(f, p, r + 3., alpha(ink, k * 0.34), 0.9);
        }
        return;
    }
    let rim = Linear::new(p - axis, p + axis)
        .add_stop(0., alpha(ink, k))
        .add_stop(0.28, alpha(ink, k * 0.48))
        .add_stop(0.72, alpha(ink, k * 0.17))
        .add_stop(1., alpha(ink, k * 0.64));
    f.stroke(
        &boundary,
        Stroke {
            style: Style::Gradient(Gradient::Linear(rim)),
            width: 1.4,
            ..Stroke::default()
        },
    );
    circle(f, p, r + 1.8, alpha(ink, k * 0.10), 3.);
}

/// Project an inclined, graduated ring through the same camera as the
/// graph. Each tick is fixed in world space and moves with the map.
fn orbit_ring(f: &mut Frame, camera: &crate::camera::Camera3D, ink: Color, polar: bool) {
    let (angle, tilt, radius) = if polar {
        (-1.13_f32, 0.39_f32, 276.)
    } else {
        (0.32, -0.43, 282.)
    };
    let (sa, ca) = angle.sin_cos();
    let (st, ct) = tilt.sin_cos();
    let b = iced::Rectangle::new(Point::ORIGIN, f.size());
    let fade = ((camera.distance - 340.) / 140.).clamp(0., 1.);
    let project = |i: usize, r: f32| {
        let (s, c) = (i as f32 * std::f32::consts::TAU / 144.).sin_cos();
        camera.project(
            r * (ca * c - sa * s * st),
            r * (sa * c + ca * s * st),
            r * s * ct,
            b,
        )
    };
    let mut previous = project(0, radius);
    for i in 1..=144 {
        let current = project(i, radius);
        if let (Some(a), Some(b)) = (previous, current) {
            let near = (1. - (b.depth - camera.distance) / radius) * 0.5;
            let k = fade * (0.12 + 0.55 * near * near);
            let strength = if polar { 0.46 } else { 0.85 };
            line(
                f,
                a.screen,
                b.screen,
                alpha(ink, k * strength),
                0.65 + near * 0.65,
            );
            if !polar {
                let tick = if i % 6 == 0 { 8. } else { 3.5 };
                if let Some(end) = project(i, radius - tick) {
                    line(f, b.screen, end.screen, alpha(ink, k), 1.);
                }
                if i % 18 == 0 {
                    diamond(f, b.screen, 2. + 4. * near, alpha(ink, (k * 1.7).min(1.)));
                }
            }
        }
        previous = current;
    }
}

pub fn compass(f: &mut Frame, c: Color, camera: &crate::camera::Camera3D) {
    let center = f.center();
    if camera.distance > 340. {
        orbit_ring(f, camera, c, true);
        orbit_ring(f, camera, c, false);
    }
    for sx in [-1., 1.] {
        for sy in [-1., 1.] {
            let p = center - Vector::new(sx * (center.x - 15.), sy * (center.y - 15.));
            let h = Vector::new(sx, 0.);
            let v = Vector::new(0., sy);
            for d in [h, v] {
                line(f, p + d * 6., p + d * 45., alpha(c, 0.7), 1.);
                diamond(f, p + d * 34., 2., c);
            }
            line(f, p + h * 20., p + v * 20., alpha(c, 0.65), 1.);
            star(f, p, 6., c);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_art_decodes_with_the_enabled_image_codecs() {
        for bytes in [
            include_bytes!("../assets/warlock.jpg").as_slice(),
            include_bytes!("../assets/tide.jpg").as_slice(),
            include_bytes!("../assets/parchment.jpg").as_slice(),
            include_bytes!("../assets/veil.jpg").as_slice(),
        ] {
            let image = image::load_from_memory(bytes).expect("valid bundled illustration");
            assert!(image.width() > 0 && image.height() > 0);
        }
    }
}
