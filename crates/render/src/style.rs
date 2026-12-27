//! What an application describes things with: colours, paints, effects and
//! transforms. All lengths are logical pixels.

use crate::image::Image;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Color(pub u32);

impl Color {
    pub const TRANSPARENT: Color = Color(0);
    pub const WHITE: Color = Color::rgb(0xffffff);
    pub const BLACK: Color = Color::rgb(0x000000);

    pub const fn rgb(hex: u32) -> Self {
        Self::rgba(hex, 255)
    }

    pub const fn rgba(hex: u32, alpha: u8) -> Self {
        let r = (hex >> 16) & 0xff;
        let g = (hex >> 8) & 0xff;
        let b = hex & 0xff;
        Color(r | (g << 8) | (b << 16) | ((alpha as u32) << 24))
    }

    /// The colour as `0xRRGGBB`, without its alpha.
    pub fn hex(self) -> u32 {
        ((self.0 & 0xff) << 16) | (self.0 & 0xff00) | ((self.0 >> 16) & 0xff)
    }

    pub fn alpha(self) -> u8 {
        (self.0 >> 24) as u8
    }

    pub fn with_alpha(self, alpha: u8) -> Color {
        Color((self.0 & 0x00ff_ffff) | (u32::from(alpha) << 24))
    }

    /// Multiplies the alpha channel.
    pub fn fade(self, factor: f32) -> Color {
        self.with_alpha((f32::from(self.alpha()) * factor.clamp(0.0, 1.0)).round() as u8)
    }

    pub fn mix(self, to: Color, t: f32) -> Color {
        let channel = |shift: u32| {
            let a = ((self.0 >> shift) & 0xff) as f32;
            let b = ((to.0 >> shift) & 0xff) as f32;
            ((a + (b - a) * t.clamp(0.0, 1.0)).round() as u32) << shift
        };
        Color(channel(0) | channel(8) | channel(16) | channel(24))
    }

    /// Straight-alpha components in 0..=1.
    pub fn to_f32(self) -> [f32; 4] {
        let c = |shift: u32| ((self.0 >> shift) & 0xff) as f32 / 255.0;
        [c(0), c(8), c(16), c(24)]
    }

    pub fn premultiplied(self) -> [f32; 4] {
        let [r, g, b, a] = self.to_f32();
        [r * a, g * a, b * a, a]
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }

    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

/// How an image maps into its rectangle.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fit {
    /// Fill the rectangle, cropping the longer side.
    #[default]
    Cover = 0,
    /// Show the whole image inside the rectangle.
    Contain = 1,
    /// Stretch to the rectangle.
    Fill = 2,
}

#[derive(Clone, Copy, Debug)]
pub struct ImageStyle {
    pub fit: Fit,
    /// Corner radius; half the side gives a circle.
    pub radius: f32,
    /// Multiplied with every texel. White leaves the image unchanged.
    pub tint: Color,
}

impl Default for ImageStyle {
    fn default() -> Self {
        ImageStyle { fit: Fit::Cover, radius: 0.0, tint: Color::WHITE }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pattern {
    /// Lines of `weight` every `cell`.
    Grid = 0,
    /// Dots of diameter `weight` every `cell`.
    Dots = 1,
    /// Diagonal stripes, `weight` wide every `cell`.
    Stripes = 2,
    /// Squares of side `cell`.
    Checker = 3,
    /// Random grain, `cell` wide.
    Noise = 4,
}

/// Gradient colour stops as (position 0..=1, colour), at most eight.
pub type Stops<'a> = &'a [(f32, Color)];

/// What fills a shape.
#[derive(Clone, Copy)]
pub enum Paint<'a> {
    Solid(Color),
    /// `angle` in degrees: 0 runs left to right, 90 top to bottom. A non-zero
    /// `shift` slides the stops and repeats them, for animation.
    Linear { angle: f32, stops: Stops<'a>, shift: f32 },
    /// Elliptical, from the centre to the edges.
    Radial { stops: Stops<'a>, shift: f32 },
    /// Sweeps clockwise around the centre from `start` degrees.
    Conic { start: f32, stops: Stops<'a> },
    Image { image: &'a Image, fit: Fit, tint: Color },
    Pattern { kind: Pattern, cell: f32, weight: f32, color: Color, background: Color, shift: [f32; 2] },
}

impl From<Color> for Paint<'_> {
    fn from(color: Color) -> Self {
        Paint::Solid(color)
    }
}

/// How far in from each side of a clip what is inside fades away, in logical
/// pixels; 0 leaves a side sharp. It looks like a CSS gradient mask and costs
/// no layer: each shape fades by itself, so where two lie on each other in the
/// faded strip the lower one shows through a little.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct EdgeFade {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// A CSS-style shadow. `blur` is the blur radius (twice the Gaussian sigma).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

impl Shadow {
    pub const fn new(x: f32, y: f32, blur: f32, color: Color) -> Self {
        Shadow { x, y, blur, spread: 0.0, color }
    }

    /// An even halo around the shape.
    pub const fn glow(blur: f32, color: Color) -> Self {
        Shadow::new(0.0, 0.0, blur, color)
    }
}

/// The top edge of a box as a sine wave.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    pub amplitude: f32,
    pub length: f32,
    /// Radians.
    pub phase: f32,
}

/// A colour matrix, as CSS `filter` functions.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Filter(pub [[f32; 4]; 3]);

impl Default for Filter {
    fn default() -> Self {
        Filter::NONE
    }
}

impl Filter {
    pub const NONE: Filter =
        Filter([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);

    /// 0 is grey, 1 unchanged, above 1 more vivid.
    pub fn saturate(s: f32) -> Filter {
        let (r, g, b) = (0.213, 0.715, 0.072);
        Filter([
            [r + (1.0 - r) * s, g - g * s, b - b * s, 0.0],
            [r - r * s, g + (1.0 - g) * s, b - b * s, 0.0],
            [r - r * s, g - g * s, b + (1.0 - b) * s, 0.0],
        ])
    }

    /// 1 is fully grey.
    pub fn grayscale(amount: f32) -> Filter {
        Filter::saturate(1.0 - amount.clamp(0.0, 1.0))
    }

    pub fn brightness(b: f32) -> Filter {
        Filter([[b, 0.0, 0.0, 0.0], [0.0, b, 0.0, 0.0], [0.0, 0.0, b, 0.0]])
    }

    pub fn contrast(c: f32) -> Filter {
        let o = 0.5 - 0.5 * c;
        Filter([[c, 0.0, 0.0, o], [0.0, c, 0.0, o], [0.0, 0.0, c, o]])
    }

    pub fn invert(amount: f32) -> Filter {
        let (d, o) = (1.0 - 2.0 * amount, amount);
        Filter([[d, 0.0, 0.0, o], [0.0, d, 0.0, o], [0.0, 0.0, d, o]])
    }

    pub fn sepia(amount: f32) -> Filter {
        let a = 1.0 - amount.clamp(0.0, 1.0);
        Filter([
            [0.393 + 0.607 * a, 0.769 - 0.769 * a, 0.189 - 0.189 * a, 0.0],
            [0.349 - 0.349 * a, 0.686 + 0.314 * a, 0.168 - 0.168 * a, 0.0],
            [0.272 - 0.272 * a, 0.534 - 0.534 * a, 0.131 + 0.869 * a, 0.0],
        ])
    }

    pub fn hue_rotate(degrees: f32) -> Filter {
        let (s, c) = degrees.to_radians().sin_cos();
        Filter([
            [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.0],
            [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.0],
            [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072, 0.0],
        ])
    }

    /// This filter followed by `next`.
    pub fn then(self, next: Filter) -> Filter {
        let mut out = [[0.0; 4]; 3];
        for (row, n) in out.iter_mut().zip(next.0) {
            for (col, value) in row.iter_mut().enumerate() {
                *value = (0..3).map(|k| n[k] * self.0[k][col]).sum::<f32>();
            }
            row[3] += n[3];
        }
        Filter(out)
    }
}

/// How a layer combines with what is below it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Blend {
    #[default]
    Normal = 0,
    Multiply = 1,
    Screen = 2,
    Overlay = 3,
    Darken = 4,
    Lighten = 5,
    Difference = 6,
    Add = 7,
    SoftLight = 8,
    ColorDodge = 9,
}

/// A 2D homography: `[x', y', w'] = M * [x, y, 1]`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Transform(pub [[f32; 3]; 3]);

impl Default for Transform {
    fn default() -> Self {
        Transform::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform =
        Transform([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    pub fn translate(x: f32, y: f32) -> Transform {
        Transform([[1.0, 0.0, x], [0.0, 1.0, y], [0.0, 0.0, 1.0]])
    }

    pub fn scale(x: f32, y: f32) -> Transform {
        Transform([[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, 1.0]])
    }

    /// Clockwise on screen.
    pub fn rotate(degrees: f32) -> Transform {
        let (s, c) = degrees.to_radians().sin_cos();
        Transform([[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]])
    }

    pub fn skew(x_degrees: f32, y_degrees: f32) -> Transform {
        let (x, y) = (x_degrees.to_radians().tan(), y_degrees.to_radians().tan());
        Transform([[1.0, x, 0.0], [y, 1.0, 0.0], [0.0, 0.0, 1.0]])
    }

    /// 3D turn about the vertical axis, seen from `distance` away.
    pub fn rotate_y(degrees: f32, distance: f32) -> Transform {
        let (s, c) = degrees.to_radians().sin_cos();
        Transform([[c, 0.0, 0.0], [0.0, 1.0, 0.0], [s / distance.max(1.0), 0.0, 1.0]])
    }

    /// 3D tilt about the horizontal axis.
    pub fn rotate_x(degrees: f32, distance: f32) -> Transform {
        let (s, c) = degrees.to_radians().sin_cos();
        Transform([[1.0, 0.0, 0.0], [0.0, c, 0.0], [0.0, s / distance.max(1.0), 1.0]])
    }

    /// This transform followed by `next`.
    pub fn then(self, next: Transform) -> Transform {
        let mut out = [[0.0; 3]; 3];
        for (i, row) in out.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                *value = (0..3).map(|k| next.0[i][k] * self.0[k][j]).sum();
            }
        }
        Transform(out)
    }

    /// The same transform with (x, y) as its origin.
    pub fn about(self, x: f32, y: f32) -> Transform {
        Transform::translate(-x, -y).then(self).then(Transform::translate(x, y))
    }

    /// Maps a point; `None` if it lands behind the viewer.
    pub fn apply(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let m = &self.0;
        let w = m[2][0] * x + m[2][1] * y + m[2][2];
        (w > 1e-4).then(|| {
            (
                (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
                (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
            )
        })
    }

    /// The same mapping when coordinates are multiplied by `scale`.
    pub(crate) fn scaled(&self, scale: f32) -> Transform {
        Transform::scale(1.0 / scale, 1.0 / scale).then(*self).then(Transform::scale(scale, scale))
    }

    pub(crate) fn rows(&self) -> [[f32; 4]; 3] {
        self.0.map(|r| [r[0], r[1], r[2], 0.0])
    }
}

/// Effects applied to a group as a whole.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LayerStyle {
    pub opacity: f32,
    /// Gaussian sigma, as CSS `filter: blur()`.
    pub blur: f32,
    pub filter: Filter,
    pub blend: Blend,
    /// Cast by the group's own outline, as CSS `drop-shadow`.
    pub shadow: Option<Shadow>,
    pub transform: Transform,
}

impl Default for LayerStyle {
    fn default() -> Self {
        LayerStyle {
            opacity: 1.0,
            blur: 0.0,
            filter: Filter::NONE,
            blend: Blend::Normal,
            shadow: None,
            transform: Transform::IDENTITY,
        }
    }
}

/// What [`crate::Canvas::backdrop`] does to the pixels behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BackdropStyle {
    /// Gaussian sigma, as CSS `backdrop-filter: blur()`.
    pub blur: f32,
    pub filter: Filter,
    /// Translucent colour laid on top.
    pub tint: Color,
}

impl Default for BackdropStyle {
    fn default() -> Self {
        BackdropStyle { blur: 12.0, filter: Filter::NONE, tint: Color::TRANSPARENT }
    }
}

/// Mouse cursor shapes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cursor {
    #[default]
    Arrow = 0,
    Pointer = 1,
    Text = 2,
    Crosshair = 3,
    Move = 4,
    ResizeHorizontal = 5,
    ResizeVertical = 6,
    NotAllowed = 7,
    /// Hidden, for applications that draw their own.
    Hidden = 8,
}
