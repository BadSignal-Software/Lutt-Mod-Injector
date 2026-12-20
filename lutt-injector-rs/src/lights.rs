use eframe::egui::{self, vec2, Color32, Stroke};
use serde::{Deserialize, Serialize};
use std::path::Path;

const PRESETS: [(&str, [[u8; 3]; 4]); 3] = [
    (
        "Festive",
        [
            [255, 86, 83],
            [255, 207, 104],
            [77, 213, 146],
            [117, 168, 255],
        ],
    ),
    (
        "Warm white",
        [
            [255, 206, 120],
            [255, 236, 190],
            [255, 185, 92],
            [255, 229, 167],
        ],
    ),
    (
        "Frost",
        [
            [114, 175, 255],
            [204, 246, 255],
            [160, 142, 255],
            [110, 221, 230],
        ],
    ),
];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Lights {
    #[serde(default)]
    saved_ms: u64,
    enabled: bool,
    style: u8,
    #[serde(default = "legacy_palette")]
    palette: u8,
    #[serde(default)]
    motion: u8,
    colors: [[u8; 3]; 4],
}
fn legacy_palette() -> u8 {
    255
}
impl Default for Lights {
    fn default() -> Self {
        Self {
            saved_ms: 0,
            enabled: true,
            style: 0,
            palette: 0,
            motion: 0,
            colors: PRESETS[0].1,
        }
    }
}
impl Lights {
    // NTFS named stream on the executable. Never open the program bytes for writing.
    fn stream(exe: &Path) -> std::path::PathBuf {
        let mut name = exe.as_os_str().to_owned();
        name.push(":LuttLights");
        name.into()
    }
    fn read(path: &Path) -> Option<Self> {
        let value: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (value.motion <= 3 && value.style <= 2).then_some(value)
    }
    pub fn load(dir: &Path) -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| dir.join("LuttInjectorRust.exe"));
        let mut value = [exe, dir.join("LuttInjector.exe")]
            .iter()
            .filter_map(|file| Self::read(&Self::stream(file)))
            .max_by_key(|l| l.saved_ms)
            .or_else(|| Self::read(&dir.join("lights.json")))
            .unwrap_or_default();
        if value.palette > 3 {
            value.palette = PRESETS
                .iter()
                .position(|p| p.1 == value.colors)
                .unwrap_or(3) as u8;
        }
        value
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let mut value = self.clone();
        value.saved_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        let path = Self::stream(&std::env::current_exe()?);
        std::fs::write(&path, serde_json::to_vec(&value)?)?;
        if Self::read(&path).as_ref() != Some(&value) {
            anyhow::bail!("Lighting settings require a writable NTFS drive.");
        }
        Ok(())
    }
    fn active(&self) -> [[u8; 3]; 4] {
        PRESETS
            .get(self.palette as usize)
            .map(|entry| entry.1)
            .unwrap_or(self.colors)
    }
    fn rainbow(index: usize, t: f32) -> [u8; 3] {
        let phase = (index as f32 / 24. - t / 12.) * std::f32::consts::TAU;
        [0., 1., 2.].map(|i| (158. + 97. * (phase - i * std::f32::consts::TAU / 3.).cos()) as u8)
    }
    fn brightness(&self, t: f32, index: usize) -> f32 {
        match self.motion {
            1 => 0.68 + 0.32 * (t * 2.1 + index as f32 * 2.4).sin(),
            2 if ((t / 0.8) as usize + index) % 2 == 0 => 0.22,
            _ => 1.,
        }
    }
    pub fn settings(&mut self, ui: &mut egui::Ui) {
        use crate::theme::*;
        ui.set_width(488.);
        ui.spacing_mut().item_spacing = vec2(4., 4.);
        ui.checkbox(
            &mut self.enabled,
            egui::RichText::new("Christmas lights").size(19.),
        );
        let row = |ui: &mut egui::Ui, title: &str, labels: &[&str], choice: &mut u8| {
            ui.label(egui::RichText::new(title).size(15.).color(CREAM_DIM));
            ui.horizontal(|ui| {
                let width = 492. / labels.len() as f32 - 4.;
                for (i, label) in labels.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(vec2(width, 44.), egui::Sense::hover());
                    if action(
                        ui,
                        r,
                        label,
                        if i == *choice as usize { VIOLET } else { TAN },
                        if i % 2 == 0 { -0.8 } else { 0.8 },
                        15.,
                        true,
                    ) {
                        *choice = i as u8;
                    }
                }
            });
        };
        row(
            ui,
            "Bulb style",
            &["Classic", "Round", "Icicle"],
            &mut self.style,
        );
        row(
            ui,
            "Light effect",
            &["Steady", "Twinkle", "Flash", "Rainbow"],
            &mut self.motion,
        );
        row(
            ui,
            "Palette",
            &["Festive", "Warm white", "Frost", "Custom"],
            &mut self.palette,
        );
        ui.horizontal(|ui| {
            for (i, rgb) in self.active().into_iter().enumerate() {
                let editable = self.palette == 3;
                let (rect, resp) = ui.allocate_exact_size(
                    vec2(if editable { 119. } else { 27. }, 34.),
                    if editable {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    },
                );
                let mut color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                ui.painter().rect(
                    rect.shrink(4.),
                    12.,
                    color,
                    Stroke::new(
                        if editable && resp.hovered() {
                            4.0_f32
                        } else {
                            2.0_f32
                        },
                        CREAM,
                    ),
                );
                if editable {
                    let id = resp.id.with("picker");
                    if resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(id));
                    }
                    egui::popup_below_widget(
                        ui,
                        id,
                        &resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.spacing_mut().slider_width = 184.;
                            if egui::color_picker::color_picker_color32(
                                ui,
                                &mut color,
                                egui::color_picker::Alpha::Opaque,
                            ) {
                                self.colors[i] = [color.r(), color.g(), color.b()];
                            }
                        },
                    );
                }
            }
            if self.palette != 3 {
                ui.label("Choose Custom to edit colours");
            }
        });
        ui.add_space(6.);
        ui.separator();
    }
    pub fn paint(&self, ui: &egui::Ui) {
        if !self.enabled {
            return;
        }
        let p = ui.painter();
        let colors = self.active();
        let t = ui.input(|i| i.time) as f32;
        if self.motion != 0 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(
                    if self.motion == 1 || self.motion == 3 {
                        50
                    } else {
                        100
                    },
                ));
        }
        let r = ui.max_rect().shrink(4.);
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        let mut index = 0;
        for pair in corners.windows(2) {
            let delta = pair[1] - pair[0];
            let count = (delta.length() / 36.).round().max(1.) as usize;
            let inward = vec2(-delta.y, delta.x).normalized();
            let tangent = delta.normalized();
            p.line_segment(
                [pair[0], pair[1]],
                Stroke::new(1.4_f32, Color32::from_rgb(54, 74, 63)),
            );
            for i in 0..count {
                let base = pair[0] + delta * ((i as f32 + 0.5) / count as f32);
                let factor = self.brightness(t, index);
                let rgb = if self.motion == 3 {
                    Self::rainbow(index, t)
                } else {
                    colors[index % 4]
                };
                let [a, b, c] = rgb.map(|v| (v as f32 * factor) as u8);
                let color = Color32::from_rgb(a, b, c);
                let center = base + inward * 5.;
                p.line_segment(
                    [base, base + inward * 3.],
                    Stroke::new(3.5_f32, Color32::from_rgb(94, 103, 82)),
                );
                for (radius, alpha) in [(10., 12u8), (7., 24)] {
                    let ch = |v: u8| (v as u16 * alpha as u16 / 255) as u8;
                    p.circle_filled(
                        center,
                        radius,
                        Color32::from_rgba_premultiplied(ch(a), ch(b), ch(c), alpha),
                    );
                }
                match self.style {
                    1 => {
                        p.circle_filled(center, 3.5, color);
                    }
                    2 => {
                        p.add(egui::Shape::convex_polygon(
                            vec![
                                center - tangent * 2.6 - inward * 2.,
                                center + tangent * 2.6 - inward * 2.,
                                center + inward * if index % 2 == 0 { 5. } else { 3. },
                            ],
                            color,
                            Stroke::NONE,
                        ));
                    }
                    _ => {
                        p.line_segment(
                            [center - inward * 1.5, center + inward * 1.5],
                            Stroke::new(5.0_f32, color),
                        );
                        for d in [-1.5, 1.5] {
                            p.circle_filled(center + inward * d, 2.5, color);
                        }
                    }
                }
                p.circle_filled(
                    center - tangent * 0.7,
                    0.85,
                    Color32::from_gray((255. * factor) as u8),
                );
                index += 1;
            }
        }
    }
}

#[test]
fn shared_light_format() {
    let lights: Lights = serde_json::from_str(
        r#"{"enabled":false,"style":2,"colors":[[1,2,3],[4,5,6],[7,8,9],[10,11,12]]}"#,
    )
    .unwrap();
    assert!(!lights.enabled);
    assert_eq!(lights.colors[3], [10, 11, 12]);
    assert!(
        serde_json::from_str::<Lights>(&serde_json::to_string(&lights).unwrap()).unwrap() == lights
    );
}

#[test]
fn idle_menu_is_stable() {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    let lights = Lights::default();
    let render = |time: f64| {
        let input = egui::RawInput {
            time: Some(time),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(940., 740.),
            )),
            ..Default::default()
        };
        let frame = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| {
                    crate::theme::scene(ui, false, "v4.0.0");
                    lights.paint(ui);
                });
        });
        let mut pixels = Vec::new();
        for clipped in ctx.tessellate(frame.shapes, frame.pixels_per_point) {
            if let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive {
                for v in mesh.vertices {
                    pixels.push((v.pos, v.color, v.uv));
                }
            }
        }
        pixels
    };
    render(0.);
    let first = render(1.);
    assert!(
        !first.is_empty() && first == render(10.),
        "Idle scene changed over time"
    );
}

#[test]
fn presets_never_overwrite_custom() {
    let mut lights = Lights::default();
    lights.colors[0] = [11, 22, 33];
    for i in 0..3 {
        lights.palette = i;
        assert_eq!(lights.active(), PRESETS[i as usize].1);
    }
    lights.palette = 3;
    assert_eq!(lights.active()[0], [11, 22, 33]);
    lights.motion = 2;
    assert_ne!(lights.brightness(0., 0), lights.brightness(0.9, 0));
    assert_ne!(lights.brightness(0., 0), lights.brightness(0., 1));
}

#[test]
fn rainbow_moves_along_the_wire() {
    assert_ne!(Lights::rainbow(0, 0.), Lights::rainbow(8, 0.));
    assert_ne!(Lights::rainbow(0, 0.), Lights::rainbow(0, 4.));
    assert_eq!(Lights::rainbow(8, 4.), Lights::rainbow(0, 0.));
}

#[cfg(windows)]
#[test]
fn attached_settings_roundtrip() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("LuttInjector.exe");
    std::fs::write(&file, b"test").unwrap();
    let mut lights = Lights::default();
    lights.motion = 3;
    std::fs::write(Lights::stream(&file), serde_json::to_vec(&lights).unwrap()).unwrap();
    assert_eq!(Lights::load(&dir).motion, 3);
    assert_eq!(std::fs::read(&file).unwrap(), b"test");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
