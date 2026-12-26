//! Embedded illustrations and scalable line art for the navigation and map.
use std::sync::LazyLock;

use crate::{
    Message,
    model::ViewTab,
    theme::{Skin, alpha, colors},
};
use iced::widget::{
    canvas::{Frame, Path, Stroke},
    horizontal_rule, image, row, rule, svg,
};
use iced::{Alignment, Color, Element, Point, Size, Vector};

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

pub fn rule<'a>() -> Element<'a, Message> {
    let bar = || {
        horizontal_rule(14).style(|t| rule::Style {
            color: alpha(colors(t).gold, 0.48),
            width: 1,
            radius: 0.into(),
            fill_mode: rule::FillMode::Full,
        })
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

/// Fixed ornament on the glass, independent of the orbiting graph.
pub fn compass(f: &mut Frame, size: Size, c: Color) {
    let center = f.center();
    let r = size.width.min(size.height) * 0.444;
    for radius in [r, r * 1.023, r * 0.82] {
        circle(f, center, radius, alpha(c, 0.17), 1.1);
    }
    for i in 0..120 {
        let a = i as f32 * std::f32::consts::TAU / 120.;
        let v = Vector::new(a.sin(), a.cos());
        let major = i % 5 == 0;
        let p = center + v * r;
        line(
            f,
            p,
            p - v * if major { 9. } else { 3. },
            alpha(c, if major { 0.5 } else { 0.22 }),
            1.,
        );
        if i % 15 == 0 {
            star(f, p, if i % 30 == 0 { 8. } else { 5. }, alpha(c, 0.9));
        }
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
