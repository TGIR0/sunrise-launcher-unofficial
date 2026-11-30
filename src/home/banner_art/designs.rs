//! The seven designs' colours and layers: each layer is an SVG in `assets/media/banners/<theme>/`,
//! drawn in one colour (and opacity) from the design, in the design's own paint order.

/// How a layer sits in the banner.
pub(super) enum Shape {
    /// Two clusters at the banner's edges (art x 0 to 310 and 1090 to 1400), and, when the layer
    /// has art between them, a middle strip (art x 310 to 1090) in its own file.
    Edges { middle: Option<&'static str> },
    /// One piece across the whole banner, stretched to its width.
    Wide,
}

pub(super) struct Layer {
    pub file: &'static str,
    pub colour: u32,
    pub alpha: f32,
    pub shape: Shape,
}

pub(super) struct Design {
    pub id: &'static str,
    /// The banner's background, from its top to its bottom.
    pub top: u32,
    pub bottom: u32,
    /// Stops between the top and the bottom, as (share of the height from the top, colour).
    pub between: &'static [(f32, u32)],
    pub layers: &'static [Layer],
}

#[rustfmt::skip]
pub(super) const DESIGNS: [Design; 7] = [
    Design {
        id: "dawn",
        top: 0x161114,
        bottom: 0x3d2b2a,
        between: &[(0.40, 0x201719), (0.72, 0x2f2224)],
        layers: &[
        Layer { file: "banners/sunrise/stars-dim.svg", colour: 0xfbf1e6, alpha: 0.22, shape: Shape::Edges { middle: Some("banners/sunrise/stars-dim-middle.svg") } },
        Layer { file: "banners/sunrise/stars.svg", colour: 0xfbf1e6, alpha: 0.55, shape: Shape::Edges { middle: Some("banners/sunrise/stars-middle.svg") } },
        Layer { file: "banners/sunrise/sparkles.svg", colour: 0xffe2b8, alpha: 0.85, shape: Shape::Edges { middle: Some("banners/sunrise/sparkles-middle.svg") } },
        Layer { file: "banners/sunrise/moon.svg", colour: 0xf6e6d2, alpha: 0.92, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/cloud-streaks.svg", colour: 0x5a3e38, alpha: 0.45, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/meteor.svg", colour: 0xffe2b8, alpha: 0.55, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/far-tableland.svg", colour: 0x4a302e, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/sunrise/far-tableland-middle.svg") } },
        Layer { file: "banners/sunrise/buttes.svg", colour: 0x5e3226, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/butte-strata.svg", colour: 0x713b2b, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/butte-rim.svg", colour: 0xa24a2c, alpha: 0.80, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/near-rock.svg", colour: 0x26140f, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/near-strata.svg", colour: 0x341c16, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/rim-light.svg", colour: 0xc2552d, alpha: 0.80, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/sunrise/junipers.svg", colour: 0x1f100d, alpha: 1.00, shape: Shape::Edges { middle: None } },
        ],
    },
    Design {
        id: "midnight",
        top: 0x0f1422,
        bottom: 0x141a2b,
        between: &[],
        layers: &[
        Layer { file: "banners/midnight/stars.svg", colour: 0xc9d4ff, alpha: 0.55, shape: Shape::Edges { middle: Some("banners/midnight/stars-middle.svg") } },
        Layer { file: "banners/midnight/moon.svg", colour: 0xdfe6ff, alpha: 0.85, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/midnight/moon-bite.svg", colour: 0x10152a, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/midnight/far-towers.svg", colour: 0x182039, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/midnight/far-towers-middle.svg") } },
        Layer { file: "banners/midnight/far-windows.svg", colour: 0x6c8cff, alpha: 0.50, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/midnight/near-towers.svg", colour: 0x212a4a, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/midnight/near-towers-middle.svg") } },
        Layer { file: "banners/midnight/near-windows.svg", colour: 0x6c8cff, alpha: 0.32, shape: Shape::Edges { middle: None } },
        ],
    },
    Design {
        id: "grove",
        top: 0x121815,
        bottom: 0x1b241e,
        between: &[(0.40, 0x151c18), (0.75, 0x19211c)],
        layers: &[
        Layer { file: "banners/grove/moon.svg", colour: 0xe9f5ea, alpha: 0.90, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/far-shore.svg", colour: 0x1c2a20, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/grove/far-shore-middle.svg") } },
        Layer { file: "banners/grove/glints.svg", colour: 0xc5e5c7, alpha: 0.35, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/reflections.svg", colour: 0x0e1510, alpha: 0.55, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/heron.svg", colour: 0xa9b9ad, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/heron-wing.svg", colour: 0x66766a, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/back-reeds.svg", colour: 0x1d2e22, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/reeds.svg", colour: 0x0c120e, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/cattail-heads.svg", colour: 0x4a3f2a, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/reed-light.svg", colour: 0x6fbf73, alpha: 0.50, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/grove/lily-pads.svg", colour: 0x2c4a32, alpha: 1.00, shape: Shape::Edges { middle: None } },
        ],
    },
    Design {
        id: "amethyst",
        top: 0x171421,
        bottom: 0x1e1a2b,
        between: &[],
        layers: &[
        Layer { file: "banners/amethyst/stars.svg", colour: 0xd9ccff, alpha: 0.50, shape: Shape::Edges { middle: Some("banners/amethyst/stars-middle.svg") } },
        Layer { file: "banners/amethyst/aurora-violet.svg", colour: 0xb18cff, alpha: 0.10, shape: Shape::Wide },
        Layer { file: "banners/amethyst/aurora-blue.svg", colour: 0x7fd6ff, alpha: 0.07, shape: Shape::Wide },
        Layer { file: "banners/amethyst/far-crystals.svg", colour: 0x2a2140, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/amethyst/far-crystals-middle.svg") } },
        Layer { file: "banners/amethyst/crystals.svg", colour: 0x3a2d5c, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/amethyst/facets.svg", colour: 0x4c3b7a, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/amethyst/glints.svg", colour: 0xb18cff, alpha: 0.55, shape: Shape::Edges { middle: None } },
        ],
    },
    Design {
        id: "ember",
        top: 0x17100e,
        bottom: 0x291912,
        between: &[(0.40, 0x1b1311), (0.75, 0x22160f)],
        layers: &[
        Layer { file: "banners/ember/stars.svg", colour: 0xf5e9e3, alpha: 0.28, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/ember/hill.svg", colour: 0x22150f, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/ember/hill-middle.svg") } },
        Layer { file: "banners/ember/trunks.svg", colour: 0x140d0b, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/ember/shaded-leaves.svg", colour: 0x5c2516, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/ember/leaves.svg", colour: 0xb34a1f, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/ember/lit-leaves.svg", colour: 0xff7a3d, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/ember/bark-light.svg", colour: 0x3a241b, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/ember/falling-leaves.svg", colour: 0xff7a3d, alpha: 0.90, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/ember/lantern-light.svg", colour: 0xffcab1, alpha: 1.00, shape: Shape::Edges { middle: None } },
        ],
    },
    Design {
        id: "graphite",
        top: 0x141416,
        bottom: 0x232326,
        between: &[(0.40, 0x17171a), (0.75, 0x1c1c1f)],
        layers: &[
        Layer { file: "banners/graphite/stars.svg", colour: 0xededee, alpha: 0.35, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/far-range.svg", colour: 0x2c2c2e, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/graphite/far-range-middle.svg") } },
        Layer { file: "banners/graphite/far-snow.svg", colour: 0x78787a, alpha: 0.50, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/mist.svg", colour: 0x3e3e40, alpha: 0.40, shape: Shape::Edges { middle: Some("banners/graphite/mist-middle.svg") } },
        Layer { file: "banners/graphite/main-range.svg", colour: 0x19191b, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/lit-faces.svg", colour: 0x2a2a2c, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/shaded-snow.svg", colour: 0x78787a, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/snow.svg", colour: 0xd4d4d8, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/ridge-light.svg", colour: 0xd4d4d8, alpha: 0.50, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/low-cloud.svg", colour: 0x2c2c2e, alpha: 0.94, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/foothills.svg", colour: 0x101012, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/foothill-rim.svg", colour: 0x545456, alpha: 0.80, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/rain-cloud.svg", colour: 0x2c2c2e, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/cloud-light.svg", colour: 0x3e3e40, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/graphite/rain.svg", colour: 0xd4d4d8, alpha: 0.22, shape: Shape::Edges { middle: None } },
        ],
    },
    Design {
        id: "parchment",
        top: 0xf1ebe0,
        bottom: 0xfbf7f0,
        between: &[],
        layers: &[
        Layer { file: "banners/parchment/sun.svg", colour: 0xf6e6c8, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/parchment/sun-outline.svg", colour: 0xb08a5f, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/parchment/rays.svg", colour: 0xb08a5f, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/parchment/birds.svg", colour: 0x8f7552, alpha: 1.00, shape: Shape::Edges { middle: None } },
        Layer { file: "banners/parchment/far-hill.svg", colour: 0xe9dfcc, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/parchment/far-hill-middle.svg") } },
        Layer { file: "banners/parchment/far-hill-outline.svg", colour: 0xb9a27f, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/parchment/far-hill-outline-middle.svg") } },
        Layer { file: "banners/parchment/trunks.svg", colour: 0x8f7552, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/parchment/trunks-middle.svg") } },
        Layer { file: "banners/parchment/crowns.svg", colour: 0xcbb48c, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/parchment/crowns-middle.svg") } },
        Layer { file: "banners/parchment/crowns-outline.svg", colour: 0x8f7552, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/parchment/crowns-outline-middle.svg") } },
        Layer { file: "banners/parchment/near-hill.svg", colour: 0xe2d4ba, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/parchment/near-hill-middle.svg") } },
        Layer { file: "banners/parchment/near-hill-outline.svg", colour: 0xa88d66, alpha: 1.00, shape: Shape::Edges { middle: Some("banners/parchment/near-hill-outline-middle.svg") } },
        Layer { file: "banners/parchment/hatching.svg", colour: 0xb9a27f, alpha: 1.00, shape: Shape::Edges { middle: None } },
        ],
    },
];
