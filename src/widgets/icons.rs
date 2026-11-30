//! The launcher's icons: the line set (Hugeicons, `sunrise_launcher_theme::line_icons`) by its
//! own name, and the launcher's names (`"home"`, `"close"`) mapped onto it.
use gpui::{prelude::*, px, svg, Hsla, Svg};

/// One of the line icons, by its Hugeicons name (`"folder-01"`), stroked in `color`.
pub(crate) fn line(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(format!("icons/line/{name}.svg"))
        .flex_none()
        .size(px(size))
        .text_color(color)
}

/// A line icon by the launcher's own name; a name the map doesn't know is a path in the pixel
/// set (`icons/<name>.svg`).
pub(crate) fn named(name: &'static str, size: f32, color: Hsla) -> Svg {
    let icon = match name {
        "home" => "dashboard-square-01",
        "package" | "box" | "archive" => "package-01",
        "puzzle" => "puzzle",
        "server" => "computer",
        "sliders" => "sliders-horizontal",
        "compass" => "compass-01",
        "settings" => "settings-01",
        "play" => "play",
        "chevron-down" => "arrow-down-01",
        "chevron-right" => "arrow-right-01",
        "search" => "search-01",
        "check" => "tick-02",
        "user" => "user",
        "shirt" => "t-shirt",
        "map" => "map",
        "plus" => "plus-sign",
        "globe" => "earth",
        "message" => "chat",
        "folder" => "folder-01",
        "close" => "cancel-01",
        "warning" => "alert-02",
        "github" => "github",
        _ => {
            return svg()
                .path(format!("icons/{name}.svg"))
                .flex_none()
                .size(px(size))
                .text_color(color)
        }
    };
    line(icon, size, color)
}
