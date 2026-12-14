//! Intro clip. Plays the embedded mp4 inline, on top of the (already built) menu, then removes itself.
//! Click or press any key to skip; a 20 s fail-safe means a bad clip can never hang the window.
//! Windows uses Media Foundation's MFPlay (the same decoders WPF's MediaElement used in the C# build).

pub const INTRO_MP4: &[u8] = include_bytes!("../Assets/intro.mp4");

#[cfg(windows)]
pub use win::Intro;
#[cfg(not(windows))]
pub use stub::Intro;

#[cfg(not(windows))]
mod stub {
    pub struct Intro;
    impl Intro {
        pub fn start(_parent: isize, _log: &dyn Fn(&str)) -> Option<Intro> {
            None
        }
        /// Returns true once the clip is finished (or was skipped).
        pub fn update(&mut self, _parent: isize, _log: &dyn Fn(&str)) -> bool {
            true
        }
    }
}

#[cfg(windows)]
mod win {
    use super::INTRO_MP4;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows::core::{implement, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{BOOL, HWND, RECT};
    use windows::Win32::Media::MediaFoundation::{
        IMFPMediaPlayer, IMFPMediaPlayerCallback, IMFPMediaPlayerCallback_Impl, MFPCreateMediaPlayer, MFP_CREATION_OPTIONS,
        MFP_EVENT_HEADER, MFP_EVENT_TYPE_ERROR, MFP_EVENT_TYPE_PLAYBACK_ENDED,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetClientRect, GetForegroundWindow, GetAncestor, SetWindowPos, GA_ROOT,
        HWND_TOP, SWP_NOZORDER, WINDOW_EX_STYLE, WS_CHILD, WS_CLIPSIBLINGS, WS_VISIBLE,
    };

    #[derive(Default)]
    struct Shared {
        ended: AtomicBool,
        error: Mutex<Option<String>>,
    }

    #[implement(IMFPMediaPlayerCallback)]
    struct Callback {
        shared: Arc<Shared>,
    }

    impl IMFPMediaPlayerCallback_Impl for Callback_Impl {
        fn OnMediaPlayerEvent(&self, peventheader: *const MFP_EVENT_HEADER) {
            if peventheader.is_null() {
                return;
            }
            let h = unsafe { &*peventheader };
            if h.eEventType == MFP_EVENT_TYPE_PLAYBACK_ENDED {
                self.shared.ended.store(true, Ordering::SeqCst);
            } else if h.eEventType == MFP_EVENT_TYPE_ERROR || h.hrEvent.is_err() {
                let msg = windows::core::Error::from(h.hrEvent).message();
                *self.shared.error.lock().unwrap() = Some(msg);
                self.shared.ended.store(true, Ordering::SeqCst);
            }
        }
    }

    pub struct Intro {
        child: HWND,
        player: Option<IMFPMediaPlayer>,
        _callback: IMFPMediaPlayerCallback,
        shared: Arc<Shared>,
        started: Instant,
        temp_file: PathBuf,
        last_size: (i32, i32),
        /// Input that was already held when the clip started must not count as a skip.
        armed: bool,
    }

    fn any_input_down() -> bool {
        // VK_LBUTTON (1) .. VK_OEM_CLEAR (0xFE)
        (1..=0xFEi32).any(|vk| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0)
    }

    impl Intro {
        pub fn start(parent: isize, log: &dyn Fn(&str)) -> Option<Intro> {
            let temp_file = std::env::temp_dir().join("LuttInjector_intro.mp4");
            if std::fs::write(&temp_file, INTRO_MP4).is_err() {
                return None; // can't stage the clip - show the menu immediately
            }
            unsafe {
                let parent = HWND(parent as *mut core::ffi::c_void);
                let mut rc = RECT::default();
                let _ = GetClientRect(parent, &mut rc);
                let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
                let hinst = GetModuleHandleW(PCWSTR::null()).ok()?;
                // A plain black child window that MFPlay renders the video into (letter-boxed, like Stretch.Uniform).
                let child = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    &HSTRING::from("STATIC"),
                    &HSTRING::from(""),
                    WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                    0,
                    0,
                    w,
                    h,
                    parent,
                    None,
                    hinst,
                    None,
                )
                .ok()?;
                let _ = SetWindowPos(child, HWND_TOP, 0, 0, w, h, SWP_NOZORDER);

                let shared = Arc::new(Shared::default());
                let callback: IMFPMediaPlayerCallback = Callback { shared: shared.clone() }.into();
                let mut player: Option<IMFPMediaPlayer> = None;
                let url = HSTRING::from(temp_file.to_string_lossy().as_ref());
                let res = MFPCreateMediaPlayer(
                    &url,
                    BOOL(1),
                    MFP_CREATION_OPTIONS(0),
                    &callback,
                    child,
                    Some(&mut player as *mut Option<IMFPMediaPlayer>),
                );
                if let Err(e) = res {
                    log(&format!("Intro clip failed to start: {}", e.message()));
                    let _ = DestroyWindow(child);
                    let _ = std::fs::remove_file(&temp_file);
                    return None;
                }
                Some(Intro {
                    child,
                    player,
                    _callback: callback,
                    shared,
                    started: Instant::now(),
                    temp_file,
                    last_size: (w, h),
                    armed: !any_input_down(),
                })
            }
        }

        /// Call once per frame. Returns true when the clip is finished / skipped (the caller then drops us).
        pub fn update(&mut self, parent: isize, log: &dyn Fn(&str)) -> bool {
            if let Some(msg) = self.shared.error.lock().unwrap().take() {
                log(&format!("Intro clip failed to play: {}", if msg.is_empty() { "unknown error" } else { &msg }));
                return true;
            }
            if self.shared.ended.load(Ordering::SeqCst) || self.started.elapsed() > Duration::from_secs(20) {
                return true;
            }
            unsafe {
                let parent_h = HWND(parent as *mut core::ffi::c_void);
                // keep the video filling the window if it is resized
                let mut rc = RECT::default();
                if GetClientRect(parent_h, &mut rc).is_ok() {
                    let size = (rc.right - rc.left, rc.bottom - rc.top);
                    if size != self.last_size {
                        let _ = SetWindowPos(self.child, HWND_TOP, 0, 0, size.0, size.1, SWP_NOZORDER);
                        if let Some(p) = &self.player {
                            let _ = p.UpdateVideo();
                        }
                        self.last_size = size;
                    }
                }
                // click / any key skips - but only while this app's window is the one in front
                let fg = GetForegroundWindow();
                if GetAncestor(fg, GA_ROOT) == parent_h || fg == parent_h {
                    let down = any_input_down();
                    if !down {
                        self.armed = true;
                    } else if self.armed {
                        return true;
                    }
                }
            }
            false
        }
    }

    impl Drop for Intro {
        fn drop(&mut self) {
            unsafe {
                if let Some(p) = self.player.take() {
                    let _ = p.Stop();
                    let _ = p.Shutdown();
                }
                let _ = DestroyWindow(self.child);
            }
            let _ = std::fs::remove_file(&self.temp_file);
        }
    }
}
