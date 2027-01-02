use iced::theme::Palette;
use iced::widget::{button, container, pick_list, text, text_input};
use iced::{Background, Border, Color, Font, Theme, color};

pub const DISPLAY: Font = Font::with_name("Cinzel");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Skin {
    #[default]
    Warlock,
    Tide,
    Parchment,
}

impl std::fmt::Display for Skin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Warlock => "Warlock",
            Self::Tide => "Moonlit Tide",
            Self::Parchment => "Parchment",
        })
    }
}

#[derive(Clone, Copy)]
pub struct Colors {
    pub bg: Color,
    pub rail: Color,
    pub panel: Color,
    pub hover: Color,
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    pub primary: Color,
    pub accent: Color,
    pub gold: Color,
    pub ok: Color,
    pub warn: Color,
    pub error: Color,
}

const WARLOCK: Colors = Colors {
    bg: color!(0x100f1c),
    rail: color!(0x161321),
    panel: color!(0x1e1b30),
    hover: color!(0x332651),
    line: color!(0x39334d),
    text: color!(0xf5f0ff),
    muted: color!(0xb8b1cc),
    primary: color!(0x7140b5),
    accent: color!(0xc9abff),
    gold: color!(0xf0cc8d),
    ok: color!(0x77e2be),
    warn: color!(0xf6bf73),
    error: color!(0xff8c9e),
};
const TIDE: Colors = Colors {
    bg: color!(0x08151e),
    rail: color!(0x0d202b),
    panel: color!(0x132e3b),
    hover: color!(0x174558),
    line: color!(0x2b4956),
    text: color!(0xe7f8ff),
    muted: color!(0xa0bfca),
    primary: color!(0x106b74),
    accent: color!(0x7ce7d9),
    gold: color!(0xbce3fb),
    ..WARLOCK
};
const PAPER: Colors = Colors {
    bg: color!(0xfbf3de),
    rail: color!(0xebe0cb),
    panel: color!(0xfffaed),
    hover: color!(0xe3d1c5),
    line: color!(0xbda982),
    text: color!(0x312332),
    muted: color!(0x504052),
    primary: color!(0x754164),
    accent: color!(0x763860),
    gold: color!(0x733705),
    ok: color!(0x00503c),
    warn: color!(0x804000),
    error: color!(0x971332),
};

impl Skin {
    pub const ALL: [Self; 3] = [Self::Warlock, Self::Tide, Self::Parchment];
    pub fn colors(self) -> Colors {
        match self {
            Self::Warlock => WARLOCK,
            Self::Tide => TIDE,
            Self::Parchment => PAPER,
        }
    }
    pub fn map_font(self) -> Font {
        if self == Self::Parchment {
            Font {
                weight: iced::font::Weight::Semibold,
                ..Font::DEFAULT
            }
        } else {
            Font::DEFAULT
        }
    }
    pub fn theme(self) -> Theme {
        let c = self.colors();
        Theme::custom(
            self.to_string(),
            Palette {
                background: c.bg,
                text: c.text,
                primary: c.primary,
                success: c.ok,
                warning: c.warn,
                danger: c.error,
            },
        )
    }
}

pub fn colors(theme: &Theme) -> Colors {
    let bg = theme.palette().background;
    if bg == PAPER.bg {
        PAPER
    } else if bg == TIDE.bg {
        TIDE
    } else {
        WARLOCK
    }
}

pub fn alpha(color: Color, a: f32) -> Color {
    Color { a, ..color }
}

pub fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(colors(theme).muted),
    }
}
pub fn accent(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(colors(theme).accent),
    }
}
pub fn gold(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(colors(theme).gold),
    }
}

pub fn language_color(language: &str) -> Color {
    match language.to_ascii_lowercase().as_str() {
        "rust" => color!(0xffae82),
        "python" => color!(0x80c7ff),
        "typescript" => color!(0x87a8ff),
        "javascript" => color!(0xfcdc77),
        "go" => color!(0x5ddcd7),
        "blood" => color!(0xf78ba8),
        "csharp" | "c#" => color!(0xc098ff),
        "java" => color!(0xf8be73),
        "kotlin" => color!(0xde8bff),
        "ruby" => color!(0xff8a88),
        _ => color!(0xd0bafa),
    }
}

pub fn language_ink(language: &str, theme: &Theme) -> Color {
    let c = language_color(language);
    if colors(theme).bg == PAPER.bg {
        Color::from_rgb(c.r * 0.47, c.g * 0.4, c.b * 0.48)
    } else {
        c
    }
}

pub fn severity_color(severity: &str, c: Colors) -> Color {
    match severity.to_ascii_lowercase().as_str() {
        "error" | "high" | "critical" => c.error,
        "warning" | "warn" | "medium" => c.warn,
        _ => c.accent,
    }
}

fn border(color: Color, radius: f32) -> Border {
    Border {
        color,
        width: 1.,
        radius: radius.into(),
    }
}
fn panel(background: Color, stroke: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(background.into()),
        border: border(stroke, radius),
        ..Default::default()
    }
}
pub fn rail_style(t: &Theme) -> container::Style {
    let c = colors(t);
    panel(c.rail, c.line, 0.)
}
pub fn card_style(t: &Theme) -> container::Style {
    let c = colors(t);
    panel(c.panel, c.line, 7.)
}
pub fn selected_card_style(t: &Theme) -> container::Style {
    let c = colors(t);
    panel(c.hover, c.accent, 7.)
}

fn control(
    c: Colors,
    status: button::Status,
    bg: Color,
    stroke: Color,
    ink: Color,
) -> button::Style {
    let disabled = status == button::Status::Disabled;
    button::Style {
        background: Some(if disabled { alpha(c.panel, 0.7) } else { bg }.into()),
        text_color: if disabled { alpha(c.muted, 0.55) } else { ink },
        border: border(if disabled { c.line } else { stroke }, 6.),
        ..Default::default()
    }
}

pub fn nav_button_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, state| {
        let c = colors(t);
        let hover = matches!(state, button::Status::Hovered | button::Status::Pressed);
        let (bg, stroke, ink) = if active {
            (c.hover, alpha(c.accent, 0.55), c.text)
        } else if hover {
            (c.panel, c.line, c.text)
        } else {
            (Color::TRANSPARENT, Color::TRANSPARENT, c.muted)
        };
        control(c, state, bg, stroke, ink)
    }
}
pub fn primary_button_style(t: &Theme, state: button::Status) -> button::Style {
    let c = colors(t);
    let stroke = if state == button::Status::Hovered {
        c.gold
    } else {
        alpha(c.accent, 0.65)
    };
    control(c, state, c.primary, stroke, Color::WHITE)
}
pub fn subtle_button_style(t: &Theme, state: button::Status) -> button::Style {
    let c = colors(t);
    let (bg, stroke) = if state == button::Status::Hovered {
        (c.hover, c.accent)
    } else {
        (c.panel, c.line)
    };
    control(c, state, bg, stroke, c.text)
}
pub fn bar_style(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: Border::default().rounded(4),
        ..Default::default()
    }
}
pub fn search_input_style(t: &Theme, status: text_input::Status) -> text_input::Style {
    let c = colors(t);
    let stroke = if matches!(status, text_input::Status::Focused { .. }) {
        c.accent
    } else {
        c.line
    };
    text_input::Style {
        background: Background::Color(c.panel),
        border: border(stroke, 6.),
        icon: c.muted,
        placeholder: c.muted,
        value: c.text,
        selection: alpha(c.accent, 0.38),
    }
}
pub fn dropdown(t: &Theme, status: pick_list::Status) -> pick_list::Style {
    let c = colors(t);
    let stroke = if matches!(status, pick_list::Status::Active) {
        c.line
    } else {
        c.accent
    };
    pick_list::Style {
        text_color: c.text,
        placeholder_color: c.muted,
        handle_color: c.gold,
        background: c.panel.into(),
        border: border(stroke, 6.),
    }
}

pub fn menu(t: &Theme) -> iced::widget::overlay::menu::Style {
    let c = colors(t);
    iced::widget::overlay::menu::Style {
        background: c.panel.into(),
        border: border(c.line, 6.),
        text_color: c.text,
        selected_text_color: c.gold,
        selected_background: c.hover.into(),
        shadow: iced::Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn luminance(c: Color) -> f32 {
        let [r, g, b, _] = c.into_linear();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    #[test]
    fn parchment_inks_remain_legible_after_depth_fading() {
        use crate::graph_canvas::{constellation, depth_alpha};
        let skin = Skin::Parchment;
        let c = skin.colors();
        let background = luminance(c.bg);
        let distant = depth_alpha(skin, 2600.);
        for ink in (0..7)
            .map(|i| constellation(i, skin))
            .chain([c.gold, c.warn, c.error, c.ok])
        {
            let l = luminance(ink);
            assert!(
                (luminance(c.panel) + 0.05) / (l + 0.05) >= 4.5,
                "caption {ink:?}"
            );
            // Linear blending is the lower-contrast case on a light backdrop.
            let blended = l * distant + background * (1. - distant);
            assert!(
                (background + 0.05) / (blended + 0.05) >= 3.,
                "distant mark {ink:?}"
            );
        }
    }
    #[test]
    fn themes_keep_their_roles_and_readable_text() {
        for skin in Skin::ALL {
            let c = colors(&skin.theme());
            assert_eq!(c.bg, skin.colors().bg);
            for ink in [c.text, c.muted, c.gold, c.accent] {
                for bg in [c.bg, c.panel, c.rail] {
                    assert!(
                        luminance(ink).max(luminance(bg)) + 0.05
                            >= 4.5 * (luminance(ink).min(luminance(bg)) + 0.05),
                        "{skin} {ink:?}"
                    );
                }
            }
        }
    }
}
