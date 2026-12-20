use eframe::egui::{self, Color32, Rounding, Stroke};

pub const BG_TOP: Color32 = Color32::from_rgb(41, 24, 30);
pub const BG_BOTTOM: Color32 = Color32::from_rgb(22, 15, 32);
pub const CREAM: Color32 = Color32::from_rgb(255, 249, 238);
pub const CREAM_DIM: Color32 = Color32::from_rgb(214, 198, 180);
pub const MUTED: Color32 = Color32::from_rgb(176, 160, 150);
pub const CARD: Color32 = Color32::from_rgb(37, 26, 40);

pub const VIOLET: Color32 = Color32::from_rgb(143, 132, 217); // primary action (install)
pub const LAVENDER: Color32 = Color32::from_rgb(178, 176, 232); // launch game
pub const OLIVE: Color32 = Color32::from_rgb(190, 189, 126); // ue4ss repair
pub const SALMON: Color32 = Color32::from_rgb(217, 152, 136); // uninstall / danger
pub const TAN: Color32 = Color32::from_rgb(201, 184, 160); // secondary / neutral

pub const LOG_HEADER: Color32 = Color32::from_rgb(190, 186, 245);
pub const LOG_ERROR: Color32 = Color32::from_rgb(240, 160, 140);
pub const LOG_WARNING: Color32 = Color32::from_rgb(226, 214, 140);
pub const LOG_OK: Color32 = Color32::from_rgb(172, 214, 156);
pub const LOG_DEFAULT: Color32 = Color32::from_rgb(231, 221, 209);

/// Colours a log line the same way `LogColor` did in MainForm.cs.
pub fn log_color(line: &str) -> Color32 {
    if line.starts_with("===") {
        LOG_HEADER
    } else if line.contains("ERROR") || line.starts_with("FAILED") {
        LOG_ERROR
    } else if line.contains("WARNING") || line.starts_with("NOTE") {
        LOG_WARNING
    } else if line.starts_with("OK:")
        || line.starts_with("Done")
        || line.starts_with("Installed")
        || line.starts_with("Found game")
    {
        LOG_OK
    } else {
        LOG_DEFAULT
    }
}

/// Applies the warm dark palette to egui's global `Visuals`/`Style`. Call once at startup.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "button".into(),
        egui::FontData::from_static(include_bytes!(
            "../../Lutt-Mod-Injector/Assets/button-font.ttf"
        )),
    );
    fonts.font_data.insert(
        "title".into(),
        egui::FontData::from_static(include_bytes!(
            "../../Lutt-Mod-Injector/Assets/title-font.ttf"
        )),
    );
    let family = fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap();
    let body = family.clone();
    family.insert(0, "button".into());
    let mut titles = family.clone();
    titles.insert(0, "title".into());
    fonts
        .families
        .insert(egui::FontFamily::Name("title".into()), titles);
    fonts
        .families
        .insert(egui::FontFamily::Name("body".into()), body);
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_TOP;
    visuals.window_fill = BG_TOP;
    visuals.extreme_bg_color = CARD;
    visuals.faint_bg_color = CARD;
    visuals.override_text_color = Some(CREAM);
    visuals.widgets.noninteractive.bg_fill = CARD;
    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.selection.bg_fill = VIOLET.linear_multiply(0.6);
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    ctx.set_style(style);
}

/// A chunky pill/rounded button filled with `fill`, outlined in cream, matching the
/// game-menu look. Returns the button's `Response` so callers can check `.clicked()`.
pub fn cozy_button(ui: &mut egui::Ui, text: &str, fill: Color32, enabled: bool) -> egui::Response {
    let desired = egui::vec2(ui.available_width(), 46.0);
    let button = egui::Button::new(
        egui::RichText::new(text)
            .color(if enabled {
                Color32::from_rgb(35, 24, 30)
            } else {
                MUTED
            })
            .strong()
            .size(16.0),
    )
    .rounding(Rounding::same(18.0))
    .fill(if enabled {
        fill
    } else {
        fill.linear_multiply(0.35)
    })
    .stroke(Stroke::new(
        2.00_f32,
        CREAM.linear_multiply(if enabled { 0.9 } else { 0.4 }),
    ))
    .min_size(desired);
    ui.add_enabled(enabled, button)
}

use egui::{pos2, vec2, Align2, FontId, Rect, Shape};

pub fn hand(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("title".into()))
}

pub fn scene(ui: &egui::Ui, busy: bool, version: &str) -> f32 {
    let p = ui.painter();
    let r = ui.max_rect();
    let mut mesh = egui::Mesh::default();
    for (point, color) in [
        (r.left_top(), Color32::from_rgb(24, 14, 21)),
        (r.right_top(), Color32::from_rgb(22, 14, 23)),
        (r.right_bottom(), Color32::from_rgb(13, 9, 24)),
        (r.left_bottom(), Color32::from_rgb(15, 10, 21)),
    ] {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(mesh);
    // Interpolate a single soft gradient instead of stacking translucent discs.
    let glow = |center: egui::Pos2, radius: f32, c: Color32, alpha: u8| {
        let mut m = egui::Mesh::default();
        let tint = |a: u8| {
            let channel = |v: u8| ((v as u16 * a as u16 + 127) / 255) as u8;
            Color32::from_rgba_premultiplied(channel(c.r()), channel(c.g()), channel(c.b()), a)
        };

        const N: u32 = 48;
        for ring in 0..=6 {
            let f = ring as f32 / 6.;
            let color = tint((alpha as f32 * (1. - f * f * (3. - 2. * f))) as u8);
            for j in 0..N {
                let dir = egui::Vec2::angled(std::f32::consts::TAU * j as f32 / N as f32);
                m.colored_vertex(center + dir * radius * f, color);
                if ring > 0 {
                    let a = ring * N + j;
                    let b = ring * N + (j + 1) % N;
                    m.add_triangle(a - N, a, b);
                    if ring > 1 {
                        m.add_triangle(a - N, b, b - N);
                    }
                }
            }
        }
        p.add(m);
    };
    let s = r.width().min(r.height());
    for (x, y, radius, c, a) in [
        (0.55, 0.5, 0.34, [150, 90, 50], 38),
        (0.9, 0.76, 0.32, [70, 60, 170], 90),
        (0.78, 0.1, 0.20, [90, 70, 160], 55),
        (0.10, 0.30, 0.20, [200, 39, 14], 150),
        (0.10, 0.30, 0.10, [255, 83, 26], 150),
        (0.36, 0.10, 0.12, [190, 34, 16], 130),
        (0.36, 0.10, 0.06, [255, 78, 20], 120),
        (0.80, 0.36, 0.11, [180, 32, 20], 70),
        (0.05, 0.84, 0.17, [255, 150, 40], 120),
        (0.05, 0.84, 0.07, [255, 210, 120], 110),
    ] {
        glow(
            pos2(x * r.width(), y * r.height()),
            s * radius,
            Color32::from_rgb(c[0], c[1], c[2]),
            a / 3,
        );
    }
    // Keep the idle scene independent of frame timing.
    for i in 0..30 {
        let phase = i as f32 * 2.39996;
        let x = (i * 137 % 997) as f32 / 997. * r.width() + 5. * phase.sin();
        let y = ((i * 197 % 991) as f32 / 991. * r.height()).rem_euclid(r.height().max(1.));
        let point = pos2(x, y);
        let alpha = (28. + 19. * phase.sin()) as u8;
        glow(point, 5., Color32::from_rgb(255, 186, 94), alpha / 2);
        ui.painter().circle_filled(
            point,
            1.3,
            Color32::from_rgba_premultiplied(alpha, alpha * 3 / 4, alpha / 3, alpha),
        );
    }
    let title = "Lıght Up The Town";
    p.text(
        pos2(35., 18.),
        Align2::LEFT_TOP,
        title,
        hand(44.),
        Color32::from_black_alpha(110),
    );
    let bounds = p.text(
        pos2(32., 14.),
        Align2::LEFT_TOP,
        title,
        hand(44.),
        Color32::WHITE,
    );
    let width = |v: &str| p.layout_no_wrap(v.into(), hand(44.), CREAM).size().x;
    let base = pos2(
        32. + (width("L") + width("Lı")) / 2.,
        14. + bounds.height() * 0.31,
    );
    let t = 0.0_f32;
    let h = bounds.height() * 0.30 * (1. + 0.07 * (9. * t).sin() + 0.04 * (23. * t + 1.).sin());
    glow(
        base - vec2(0., h * 0.4),
        h * 1.7,
        Color32::from_rgb(255, 160, 50),
        85,
    );
    for (k, color) in [
        (1., Color32::from_rgb(255, 176, 56)),
        (0.55, Color32::from_rgb(255, 236, 170)),
    ] {
        let d = k * h;
        let c = base - vec2(0., d * 0.21);
        p.circle_filled(c, d * 0.21, color);
        p.add(Shape::convex_polygon(
            vec![
                c - vec2(d * 0.21, 0.),
                base + vec2(k * 1.6 * (t * 5.).sin(), -d),
                c + vec2(d * 0.21, 0.),
            ],
            color,
            Stroke::NONE,
        ));
    }
    p.text(
        pos2(r.right() - 32., 14.),
        Align2::RIGHT_TOP,
        version,
        FontId::proportional(13.),
        MUTED,
    );

    p.text(
        pos2(36., bounds.bottom() + 2.),
        Align2::LEFT_TOP,
        if busy {
            "mod injector  ·  tidying up your mods…"
        } else {
            "mod injector"
        },
        hand(20.),
        Color32::from_rgb(205, 198, 244),
    )
    .bottom()
        + 4.
}

pub fn action(
    ui: &mut egui::Ui,
    r: Rect,
    label: &str,
    fill: Color32,
    tilt: f32,
    size: f32,
    enabled: bool,
) -> bool {
    let resp = ui.interact(
        r,
        ui.id().with(label),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let hot = enabled && (resp.hovered() || resp.has_focus());
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    let down = resp.is_pointer_button_down_on() && enabled;
    let center = r.center() + vec2(0., if down { 2. } else { 0. });
    let angle = tilt.to_radians() * if hot { 0.3 } else { 1. };
    let rot = egui::emath::Rot2::from_angle(angle);
    let half = r.shrink(5.).size()
        * if down {
            0.485
        } else if hot {
            0.52
        } else {
            0.5
        };
    let face = |inset: f32, dy: f32, top: bool, color: Color32| {
        let v = half - vec2(inset, inset);
        let rad = (half.y * 0.78 - inset).max(1.);
        let mut pts = Vec::new();
        for (i, (x, y)) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
            .into_iter()
            .enumerate()
        {
            if top && i >= 2 {
                pts.push(center + rot * vec2(x * v.x, -v.y * 0.04));
                continue;
            }
            for j in 0..=8 {
                let a = (2. + i as f32 + j as f32 / 8.) * std::f32::consts::FRAC_PI_2;
                pts.push(
                    center
                        + rot
                            * vec2(
                                x * (v.x - rad) + rad * a.cos(),
                                dy + y * (v.y - rad) + rad * a.sin(),
                            ),
                );
            }
        }
        p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    };
    face(0., 5., false, Color32::from_black_alpha(80));
    face(
        0.,
        0.,
        false,
        if hot {
            Color32::WHITE
        } else if enabled {
            CREAM
        } else {
            MUTED
        },
    );
    face(
        5.,
        0.,
        false,
        if enabled {
            fill
        } else {
            fill.gamma_multiply(0.45)
        },
    );
    face(5., 0., true, {
        let mix = |v: u8| v + ((255 - v) as f32 * if hot { 0.28 } else { 0.18 }) as u8;
        if enabled {
            Color32::from_rgb(mix(fill.r()), mix(fill.g()), mix(fill.b()))
        } else {
            Color32::from_black_alpha(12)
        }
    });
    // Keep glyphs on the physical pixel grid even when the face is tilted.
    let mut size = size;
    let pixels = ui.ctx().pixels_per_point();
    let ink = if enabled { CREAM } else { CREAM_DIM };
    let text = loop {
        let g = p.layout_no_wrap(label.into(), FontId::proportional(size), ink);
        if g.size().x <= half.x * 2. - 22. || size <= 11. {
            break g;
        }
        size -= 0.5;
    };
    let origin = center - text.size() * 0.5;
    let origin = pos2(
        (origin.x * pixels).round() / pixels,
        (origin.y * pixels).round() / pixels,
    );
    p.galley_with_override_text_color(
        origin + vec2(0., 1. / pixels),
        text.clone(),
        Color32::from_black_alpha(105),
    );
    p.galley(origin, text, ink);
    enabled && resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_fits_minimum_and_default_windows() {
        let ctx = egui::Context::default();
        install(&ctx);
        for (width, height) in [(860., 660.), (940., 740.)] {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none())
                    .show(ctx, |ui| {
                        let top = scene(ui, false, "v4.0.0") + 98.;
                        let bh = ((height - 146. - top) / 6.).clamp(42., 58.);
                        let bottom = top + bh * 6. + 60.;
                        assert!(bottom <= height - 55., "menu overlaps badge at {height}");
                        let r = Rect::from_min_size(pos2(width - 352., top), vec2(268., bh));
                        action(ui, r, "install / repair ue4ss", OLIVE, -1., 21., true);
                        let text = ui.painter().layout_no_wrap(
                            "install / repair ue4ss".into(),
                            FontId::proportional(21.),
                            CREAM,
                        );
                        assert!(text.size().x < 258., "button text too wide");
                    });
            });
            assert!(!ctx
                .tessellate(output.shapes, output.pixels_per_point)
                .is_empty());
        }
    }
}
