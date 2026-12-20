//! Original silent clip, encoded as a sequence of JPEGs for standalone playback.
//! Regenerate from the repository root with
//! ffmpeg -i Lutt-Mod-Injector/Assets/intro.mp4 -vf scale=960:540 -threads 2 -q:v 5 -f mjpeg lutt-injector-rs/assets/intro.mjpg
use eframe::egui;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const CLIP: &[u8] = include_bytes!("../assets/intro.mjpg");
const FPS: f64 = 30.0;

// FFmpeg emits standalone JPEGs with an EOI marker after each frame.
fn frames(mut bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let end = bytes
            .iter()
            .enumerate()
            .find(|(i, b)| **b == 0xd9 && *i > 0 && bytes[*i - 1] == 0xff)?
            .0
            + 1;
        let (frame, tail) = bytes.split_at(end);
        bytes = tail;
        Some(frame)
    })
}

pub struct Intro {
    deadline: Option<Instant>,
    receiver: Receiver<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
}

impl Intro {
    pub fn new(_: &egui::Context) -> Self {
        let (sender, receiver) = sync_channel(8);
        std::thread::spawn(move || {
            for frame in frames(CLIP) {
                let Ok(image) =
                    image::load_from_memory_with_format(frame, image::ImageFormat::Jpeg)
                else {
                    break;
                };
                let rgb = image.into_rgb8();
                let pixels = egui::ColorImage::from_rgb(
                    [rgb.width() as usize, rgb.height() as usize],
                    rgb.as_raw(),
                );
                if sender.send(pixels).is_err() {
                    break;
                }
            }
        });
        Self {
            deadline: None,
            receiver,
            texture: None,
        }
    }
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input(|i| {
            i.pointer.any_click()
                || i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
        }) {
            return true;
        }
        // Advance at most once per presentation. A delayed render must not
        // discard the decoded frames waiting in the bounded queue.
        let now = Instant::now();
        let due = self.deadline.unwrap_or(now);
        if now >= due {
            match self.receiver.try_recv() {
                Ok(image) => {
                    let period = Duration::from_secs_f64(1. / FPS);
                    self.deadline = Some(if now.duration_since(due) > period {
                        now + period
                    } else {
                        due + period
                    });
                    if let Some(texture) = &mut self.texture {
                        texture.set_partial([0, 0], image, egui::TextureOptions::LINEAR);
                    } else {
                        self.texture =
                            Some(ctx.load_texture("intro", image, egui::TextureOptions::LINEAR));
                    }
                }
                Err(TryRecvError::Empty) => (),
                Err(TryRecvError::Disconnected) => return true,
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::BLACK))
            .show(ctx, |ui| {
                if let Some(texture) = &self.texture {
                    let r = ui.max_rect();
                    let size = texture.size_vec2();
                    let scale = (r.width() / size.x).min(r.height() / size.y);
                    ui.painter().image(
                        texture.id(),
                        egui::Rect::from_center_size(r.center(), size * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                }
            });
        // Follow display vsync during playback instead of adding a timer to each render.
        ctx.request_repaint();
        false
    }
}

#[test]
fn intro_matches_source_duration() {
    let data: Vec<_> = frames(CLIP).collect();
    assert_eq!(data.len(), 375);
    for frame in [data[0], data[187], data[374]] {
        let image = image::load_from_memory(frame).unwrap();
        assert_eq!((image.width(), image.height()), (960, 540));
    }
}
pub(crate) fn load_logo_image() -> egui::ColorImage {
    let bytes = include_bytes!("../assets/badsignal-logo.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let img = img.to_rgba8();
            let (w, h) = img.dimensions();
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw())
        }
        Err(_) => egui::ColorImage::new([1, 1], egui::Color32::TRANSPARENT),
    }
}

#[test]
#[ignore = "real-time playback check"]
fn playback_timing() {
    let ctx = egui::Context::default();
    let mut intro = Intro::new(&ctx);
    let start = Instant::now();
    let mut count = 0;
    let mut done = false;
    while !done && start.elapsed().as_secs() < 40 {
        let output = ctx.run(Default::default(), |ctx| {
            done = intro.ui(ctx);
        });
        for (_, delta) in output.textures_delta.set {
            if delta.image.size() == [960, 540] {
                if count > 0 {
                    assert_eq!(delta.pos, Some([0, 0]));
                }
                count += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    println!("{} video frames in {:?}", count, start.elapsed());
    assert!(done);
    assert_eq!(count, 375);
}
