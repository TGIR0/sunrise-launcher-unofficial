//! The banner art of the built-in themes that have a design (Sunrise's night, Midnight, Grove,
//! Amethyst, Ember, Graphite, Parchment): a background gradient and layers of one-colour SVGs,
//! with no band of ground of its own under them (the panel below is the ground). Sunrise's day
//! keeps its painted banner, and any theme without a design its own scene.
//!
//! The art is drawn 1400 px wide and 208 px tall. Two clusters stand at the banner's edges (art
//! x 0 to 310 on the left, 1090 to 1400 on the right) and keep their size whatever the banner's
//! width; the strip between them (310 to 1090) is low and quiet, centred between the clusters,
//! cut at their edges when the banner is narrower than the art and stretched when it is wider.
//! A layer's SVG is a mask filled with the layer's colour, so each colour is its own file.
mod assets;
mod designs;

pub(crate) use assets::asset;
use designs::{Design, Layer, Shape, DESIGNS};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, svg, Div, Hsla,
};

/// The art's width and height, and the width of each edge cluster, in px.
const ART_WIDTH: f32 = 1400.;
const ART_HEIGHT: f32 = 208.;
const CLUSTER: f32 = 310.;
/// The middle strip's own width in the art (310 to 1090).
const MIDDLE: f32 = ART_WIDTH - 2. * CLUSTER;

/// The design for the built-in theme `id`, drawn over the whole banner (a box filling it, art
/// standing on its bottom edge), or None for a theme without one.
pub(crate) fn banner_art(id: &str) -> Option<Div> {
    let design = DESIGNS.iter().find(|d| d.id == id)?;
    Some(
        div()
            .absolute()
            .inset_0()
            .child(background(design))
            .child(layers(design)),
    )
}

/// The design's background, from its top colour to its bottom one through the stops between.
/// A GPUI gradient takes two stops, so each pair of neighbouring stops is a band of its own, as
/// tall as the share of the banner between them, over the plain top-to-bottom gradient (which
/// is all a design without stops between has, and fills any hairline between the bands).
fn background(design: &Design) -> Div {
    let colour = |c: u32| Hsla::from(rgb(c));
    let gradient = |top: u32, bottom: u32| {
        linear_gradient(
            180.,
            linear_color_stop(colour(top), 0.),
            linear_color_stop(colour(bottom), 1.),
        )
    };
    let plain = div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .bg(gradient(design.top, design.bottom));
    if design.between.is_empty() {
        return plain;
    }
    let stops: Vec<(f32, u32)> = std::iter::once((0., design.top))
        .chain(design.between.iter().copied())
        .chain(std::iter::once((1., design.bottom)))
        .collect();
    stops.windows(2).fold(plain, |bands, pair| {
        let ((from, top), (to, bottom)) = (pair[0], pair[1]);
        bands.child(
            div()
                .flex_none()
                .w_full()
                .h(relative(to - from))
                .bg(gradient(top, bottom)),
        )
    })
}

/// The design's layers in paint order, in a box as tall as the art on the banner's bottom edge.
fn layers(design: &Design) -> Div {
    design.layers.iter().fold(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(ART_HEIGHT))
            .overflow_hidden(),
        |art, layer| {
            let fill = Hsla::from(rgb(layer.colour)).opacity(layer.alpha);
            match &layer.shape {
                Shape::Wide => art.child(
                    svg()
                        .path(layer.file)
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(ART_HEIGHT))
                        .text_color(fill),
                ),
                Shape::Edges { middle } => art.child(edges(layer, *middle, fill)),
            }
        },
    )
}

/// One layer's two clusters and its middle strip. The clusters show the edge parts of the whole
/// art's file through a window; the strip has a file of its own, as wide as the box between the
/// clusters allows but never narrower than its art, centred.
fn edges(layer: &Layer, middle: Option<&'static str>, fill: Hsla) -> Div {
    let whole = || {
        svg()
            .path(layer.file)
            .absolute()
            .top_0()
            .w(px(ART_WIDTH))
            .h(px(ART_HEIGHT))
            .text_color(fill)
    };
    let window = || {
        div()
            .absolute()
            .top_0()
            .w(px(CLUSTER))
            .h(px(ART_HEIGHT))
            .overflow_hidden()
    };
    div()
        .absolute()
        .inset_0()
        .child(window().left_0().child(whole().left_0()))
        .child(
            window()
                .right_0()
                .child(whole().left(px(-(ART_WIDTH - CLUSTER)))),
        )
        .when_some(middle, |d, file| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(CLUSTER))
                    .right(px(CLUSTER))
                    .h(px(ART_HEIGHT))
                    .overflow_hidden()
                    .flex()
                    .justify_center()
                    .child(
                        svg()
                            .path(file)
                            .flex_none()
                            .w_full()
                            .min_w(px(MIDDLE))
                            .h(px(ART_HEIGHT))
                            .text_color(fill),
                    ),
            )
        })
}
