//! "Cozy" look: palette, shape builders and text helpers. Pure presentation – mirrors CozyUI.cs.

use egui::epaint::{Mesh, TextShape};
use egui::{pos2, vec2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke};
use std::sync::Arc;

// ── palette (sampled by eye from the game's main menu) ──
pub const BG_TOP: Color32 = Color32::from_rgb(41, 24, 30);
pub const BG_BOTTOM: Color32 = Color32::from_rgb(22, 15, 32);
pub const CREAM: Color32 = Color32::from_rgb(255, 249, 238);
pub const CREAM_DIM: Color32 = Color32::from_rgb(214, 198, 180);
pub const MUTED: Color32 = Color32::from_rgb(176, 160, 150);
pub const CARD: Color32 = Color32::from_rgb(37, 26, 40);

pub const VIOLET: Color32 = Color32::from_rgb(143, 132, 217);
pub const LAVENDER: Color32 = Color32::from_rgb(178, 176, 232);
pub const OLIVE: Color32 = Color32::from_rgb(190, 189, 126);
pub const SALMON: Color32 = Color32::from_rgb(217, 152, 136);
pub const TAN: Color32 = Color32::from_rgb(201, 184, 160);

// ── fonts ──
pub fn hand(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("hand".into()))
}
pub fn button_face(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("button".into()))
}

// ── colour helpers (all inputs opaque unless stated) ──
pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
pub fn alpha(c: Color32, a: i32) -> Color32 {
    rgba(c.r(), c.g(), c.b(), a.clamp(0, 255) as u8)
}
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}
pub fn darken(c: Color32, f: f32) -> Color32 {
    Color32::from_rgb((c.r() as f32 * f) as u8, (c.g() as f32 * f) as u8, (c.b() as f32 * f) as u8)
}

// ── transform: translate · rotate · scale (the order GDI+ applied in the C# painter) ──
#[derive(Clone, Copy)]
pub struct Xf {
    o: Pos2,
    cos: f32,
    sin: f32,
    s: f32,
}
impl Xf {
    pub fn new(origin: Pos2, degrees: f32, scale: f32) -> Self {
        let r = degrees.to_radians();
        Self { o: origin, cos: r.cos(), sin: r.sin(), s: scale }
    }
    pub fn apply(&self, p: Pos2) -> Pos2 {
        let (x, y) = (p.x * self.s, p.y * self.s);
        pos2(self.o.x + x * self.cos - y * self.sin, self.o.y + x * self.sin + y * self.cos)
    }
    pub fn all(&self, pts: &[Pos2]) -> Vec<Pos2> {
        pts.iter().map(|p| self.apply(*p)).collect()
    }
}

// ── shapes ──
/// Rounded rectangle with an individual radius per corner (the slightly wonky, hand-cut look).
/// Corner order: top-left, top-right, bottom-right, bottom-left.
pub fn rounded_pts(r: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let max = (r.width().min(r.height()) / 2.0).max(1.0);
    let [tl, tr, br, bl] = radii.map(|v| v.clamp(1.0, max));
    let mut pts = Vec::with_capacity(48);
    let mut arc = |cx: f32, cy: f32, rad: f32, a0: f32, a1: f32| {
        const STEPS: usize = 10;
        for i in 0..=STEPS {
            let a = (a0 + (a1 - a0) * i as f32 / STEPS as f32).to_radians();
            pts.push(pos2(cx + rad * a.cos(), cy + rad * a.sin()));
        }
    };
    arc(r.left() + tl, r.top() + tl, tl, 180.0, 270.0);
    arc(r.right() - tr, r.top() + tr, tr, 270.0, 360.0);
    arc(r.right() - br, r.bottom() - br, br, 0.0, 90.0);
    arc(r.left() + bl, r.bottom() - bl, bl, 90.0, 180.0);
    pts
}
pub fn rounded_uniform(r: Rect, radius: f32) -> Vec<Pos2> {
    rounded_pts(r, [radius; 4])
}

/// Keep only the part of a convex polygon above `y_limit` (Sutherland–Hodgman against one half-plane).
pub fn clip_above(pts: &[Pos2], y_limit: f32) -> Vec<Pos2> {
    let mut out = Vec::new();
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let (ain, bin) = (a.y <= y_limit, b.y <= y_limit);
        if ain {
            out.push(a);
        }
        if ain != bin {
            let t = (y_limit - a.y) / (b.y - a.y);
            out.push(pos2(a.x + (b.x - a.x) * t, y_limit));
        }
    }
    out
}

pub fn fill(painter: &Painter, pts: Vec<Pos2>, color: Color32) {
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}
pub fn outline(painter: &Painter, pts: Vec<Pos2>, color: Color32, width: f32) {
    painter.add(Shape::closed_line(pts, Stroke::new(width, color)));
}

/// Soft round glow (bokeh / lantern light): opaque-ish centre fading linearly to nothing at the rim.
pub fn glow(painter: &Painter, cx: f32, cy: f32, radius: f32, c: Color32, a: i32) {
    if radius <= 0.5 {
        return;
    }
    const N: usize = 40;
    let centre = alpha(c, a);
    let rim = rgba(c.r(), c.g(), c.b(), 0);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(pos2(cx, cy), centre);
    for i in 0..N {
        let t = std::f32::consts::TAU * i as f32 / N as f32;
        mesh.colored_vertex(pos2(cx + radius * t.cos(), cy + radius * t.sin()), rim);
    }
    for i in 0..N {
        mesh.add_triangle(0, 1 + i as u32, 1 + ((i + 1) % N) as u32);
    }
    painter.add(Shape::mesh(mesh));
}

/// Vertical two-colour gradient filling `r`.
pub fn vertical_gradient(painter: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Dark vignette: transparent centre fading to `edge` at the rectangle's border.
pub fn vignette(painter: &Painter, r: Rect, edge: Color32) {
    let centre = rgba(0, 0, 0, 0);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(r.center(), centre);
    for p in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
        mesh.colored_vertex(p, edge);
    }
    for i in 0..4u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 4);
    }
    painter.add(Shape::mesh(mesh));
}

fn bezier(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, out: &mut Vec<Pos2>) {
    const N: usize = 14;
    for i in 1..=N {
        let t = i as f32 / N as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0.x + 3.0 * u * u * t * p1.x + 3.0 * u * t * t * p2.x + t * t * t * p3.x;
        let y = u * u * u * p0.y + 3.0 * u * u * t * p1.y + 3.0 * u * t * t * p2.y + t * t * t * p3.y;
        out.push(pos2(x, y));
    }
}

/// Candle flame: round base at (cx, base_y), tip leaning by `sway`.
pub fn flame(painter: &Painter, cx: f32, base_y: f32, w: f32, h: f32, sway: f32, col: Color32) {
    let tip = pos2(cx + sway, base_y - h);
    let mut pts = vec![pos2(cx, base_y)];
    bezier(pos2(cx, base_y), pos2(cx + w * 0.8, base_y), pos2(cx + w * 0.6, base_y - h * 0.55), tip, &mut pts);
    bezier(tip, pos2(cx - w * 0.6, base_y - h * 0.55), pos2(cx - w * 0.8, base_y), pos2(cx, base_y), &mut pts);
    pts.pop();
    fill(painter, pts, col);
}

/// Dark rounded panel with a cream outline – sits behind the native text boxes.
pub fn card_panel(painter: &Painter, r: Rect, radius: f32, bright: bool) {
    let shadow = Rect::from_min_size(r.min + vec2(0.0, 4.0), r.size());
    fill(painter, rounded_uniform(shadow, radius), rgba(0, 0, 0, 60));
    fill(painter, rounded_uniform(r, radius), CARD);
    let (col, w) = if bright { (CREAM, 3.0) } else { (alpha(CREAM_DIM, 170), 2.5) };
    outline(painter, rounded_uniform(r, radius), col, w);
}

// ── text ──
pub fn galley(painter: &Painter, text: &str, font: FontId, color: Color32) -> Arc<egui::Galley> {
    painter.layout_no_wrap(text.to_string(), font, color)
}

pub fn text_at(painter: &Painter, pos: Pos2, text: &str, font: FontId, color: Color32) -> Rect {
    let g = galley(painter, text, font, color);
    let r = Rect::from_min_size(pos, g.size());
    painter.galley(pos, g, color);
    r
}

/// Single line, trimmed with an ellipsis to fit `width` (StringTrimming.EllipsisCharacter).
pub fn text_ellipsized(painter: &Painter, pos: Pos2, width: f32, text: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let g = painter.layout_job(job);
    painter.galley(pos, g, color);
}

/// Text centred on a point, rotated by `xf` (used for button lettering).
pub fn text_centered_xf(painter: &Painter, xf: Xf, local_centre: Pos2, text: &str, font: FontId, color: Color32, tilt_deg: f32) {
    let g = galley(painter, text, font, color);
    let local_tl = pos2(local_centre.x - g.size().x / 2.0, local_centre.y - g.size().y / 2.0);
    let pos = xf.apply(local_tl);
    painter.add(Shape::Text(TextShape::new(pos, g, color).with_angle(tilt_deg.to_radians())));
}

/// Largest button-face font (not above `px`) whose text fits in `max_width`.
pub fn fit_button(painter: &Painter, text: &str, px: f32, max_width: f32) -> f32 {
    let mut s = px;
    while s > 9.0 {
        if galley(painter, text, button_face(s), CREAM).size().x <= max_width {
            return s;
        }
        s -= 0.5;
    }
    9.0
}
