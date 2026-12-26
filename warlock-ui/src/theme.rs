use iced::border::Radius;
use iced::theme::{Palette, Theme};
use iced::widget::{button, container, text_input};
use iced::{Background, Border, Color};

pub const BG_CANVAS: Color = Color::from_rgb(0.035, 0.031, 0.051); // #09080d
pub const BG_RAIL: Color = Color::from_rgb(0.051, 0.047, 0.067); // #0d0c11
pub const BG_CARD: Color = Color::from_rgb(0.067, 0.063, 0.086); // #111016
pub const BG_SELECTED: Color = Color::from_rgb(0.110, 0.090, 0.145); // #1c1725
pub const BORDER_SUBTLE: Color = Color::from_rgb(0.129, 0.118, 0.157); // #211e28
pub const ACCENT: Color = Color::from_rgb(0.498, 0.357, 0.839); // #7f5bd6
pub const ACCENT_LIGHT: Color = Color::from_rgb(0.667, 0.549, 1.0); // #aa8cff
pub const TEXT_PRIMARY: Color = Color::from_rgb(0.957, 0.941, 0.984); // #f4f0fb
pub const TEXT_MUTED: Color = Color::from_rgb(0.557, 0.529, 0.592); // #8e8797
pub const SEVERITY_HIGH: Color = Color::from_rgb(0.937, 0.325, 0.314); // #ef5350
pub const SEVERITY_WARN: Color = Color::from_rgb(0.961, 0.620, 0.043); // #f59e0b
pub const STATUS_OK: Color = Color::from_rgb(0.290, 0.871, 0.502); // #4ade80

pub fn warlock_theme() -> Theme {
    Theme::custom(
        "Warlock Dark".to_owned(),
        Palette {
            background: BG_CANVAS,
            text: TEXT_PRIMARY,
            primary: ACCENT,
            success: STATUS_OK,
            danger: SEVERITY_HIGH,
        },
    )
}

pub fn language_color(language: &str) -> Color {
    match language.to_ascii_lowercase().as_str() {
        "rust" => Color::from_rgb(0.92, 0.45, 0.25),
        "python" => Color::from_rgb(0.32, 0.67, 0.95),
        "typescript" => Color::from_rgb(0.24, 0.52, 0.92),
        "javascript" => Color::from_rgb(0.95, 0.82, 0.26),
        "go" => Color::from_rgb(0.18, 0.80, 0.84),
        "blood" => Color::from_rgb(0.88, 0.22, 0.38),
        "csharp" | "c#" => Color::from_rgb(0.62, 0.42, 0.96),
        "java" => Color::from_rgb(0.89, 0.55, 0.24),
        "kotlin" => Color::from_rgb(0.75, 0.44, 0.98),
        "ruby" => Color::from_rgb(0.85, 0.25, 0.30),
        _ => ACCENT_LIGHT,
    }
}

pub fn severity_color(severity: &str) -> Color {
    match severity.to_ascii_lowercase().as_str() {
        "error" | "high" | "critical" => SEVERITY_HIGH,
        "warning" | "warn" | "medium" => SEVERITY_WARN,
        _ => ACCENT_LIGHT,
    }
}

pub fn rail_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_RAIL)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: Radius::from(0.0),
        },
        ..Default::default()
    }
}

pub fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_CARD)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: Radius::from(8.0),
        },
        ..Default::default()
    }
}

pub fn selected_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SELECTED)),
        border: Border {
            color: ACCENT,
            width: 1.0,
            radius: Radius::from(8.0),
        },
        ..Default::default()
    }
}

pub fn nav_button_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let bg = if active {
            BG_SELECTED
        } else if matches!(status, button::Status::Hovered) {
            BG_CARD
        } else {
            Color::TRANSPARENT
        };
        let border_color = if active { ACCENT } else { Color::TRANSPARENT };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { TEXT_PRIMARY } else { TEXT_MUTED },
            border: Border {
                color: border_color,
                width: 1.0,
                radius: Radius::from(7.0),
            },
            ..Default::default()
        }
    }
}

pub fn primary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => ACCENT_LIGHT,
        button::Status::Disabled => BORDER_SUBTLE,
        _ => ACCENT,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(7.0),
        },
        ..Default::default()
    }
}

pub fn subtle_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => BG_SELECTED,
        _ => BG_CARD,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: Radius::from(7.0),
        },
        ..Default::default()
    }
}

pub fn bar_style(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(3.0),
        },
        ..Default::default()
    }
}

pub fn search_input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused => ACCENT,
        _ => BORDER_SUBTLE,
    };
    text_input::Style {
        background: Background::Color(BG_CARD),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: Radius::from(7.0),
        },
        icon: TEXT_MUTED,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: ACCENT,
    }
}
