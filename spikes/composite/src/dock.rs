//! One Dock tile per process, following the most recently focused window.
//! The OS owns attention; runtime icon frames never mutate signed resources.
#[path = "dock_attention.rs"]
mod attention;
#[cfg(target_os = "macos")]
use nus_render::{
    dock_icon::{self, Face},
    Color,
};

#[derive(Default)]
pub struct Dock {
    #[cfg(target_os="macos")]
    mercury_motion: Option<mercury_motion::Mercury>,
    #[cfg(target_os="macos")]
    mercury_revision: u64,
    quitting: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    signal: Option<nus_render::Color>,
    #[cfg(target_os = "macos")]
    images: Vec<objc2::rc::Retained<objc2_app_kit::NSImage>>,
    #[cfg(target_os = "macos")]
    shown: Option<Face>,
    #[cfg(target_os = "macos")]
    cycle: attention::Cycle,
    #[cfg(target_os = "macos")]
    request: Option<isize>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    desktop: attention::Desktop,
    #[cfg(target_os = "macos")]
    renderer: Option<Renderer>,
    #[cfg(target_os = "macos")]
    launch: Option<launch::Launch>,
    #[cfg(target_os = "linux")]
    publisher: Option<linux::Publisher>,
    #[cfg(target_os="linux")]
    mercury_seen: bool,
    #[cfg(target_os="linux")]
    icon_seen: Option<crate::app_icon::Choice>,
}

impl Dock {
    /// Install the correct, pre-rendered icon before PATH, CEF and GPU setup.
    /// Launch Services uses the same artwork from the bundle before main runs.
    pub fn bootstrap() -> Self {
        if crate::background_check::enabled() { return Self::default(); }
        let mut dock = Self::default();
        #[cfg(target_os = "macos")]
        if objc2::MainThreadMarker::new().is_some() {
            let launch = launch::Launch::new();
            dock.images = launch.images();
            dock.shown = Some(Face::Newsreader);
            dock.launch = Some(launch);
        }
        dock
    }

    pub fn begin_launch(&mut self, reduced: bool) {
        if crate::background_check::enabled() { return; }
        #[cfg(target_os = "macos")]
        if crate::app_icon::mercury() {
            self.launch = None;
            self.mercury_revision = crate::mercury::presentation_revision();
            self.mercury_motion = Some(mercury_motion::Mercury::new(reduced, true, self.signal.unwrap_or(nus_render::theme::signal::RED)));
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(launch) = &mut self.launch {
            launch.begin(reduced);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = reduced;
    }

    /// The window is ready; finish the current font cycle without delaying it
    /// or requesting another native bounce.
    pub fn finish_launch(&mut self) {
        if crate::background_check::enabled() { return; }
        #[cfg(target_os = "macos")]
        if let Some(launch) = &mut self.launch {
            launch.ready();
            register_bundle();
        }
    }

    /// Release the temporary running icon while AppKit is still alive. Leaving
    /// it installed until process teardown can expose the Dock's cached fallback.
    /// `None` restores the signed bundle's canonical, multi-resolution artwork.
    pub fn prepare_quit(&mut self) {
        if crate::background_check::enabled() { return; }
        if std::mem::replace(&mut self.quitting, true) {
            return;
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        self.desktop.stop();
        #[cfg(target_os = "macos")]
        {
            self.launch = None;
            self.mercury_motion = None;
            self.stop();
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                unsafe {
                    objc2_app_kit::NSApplication::sharedApplication(mtm)
                        .setApplicationIconImage(None);
                }
                trace(
                    "quit-default",
                    Some(Face::Newsreader),
                    nus_render::theme::signal::RED,
                );
            }
        }
    }

    /// Called on the event-loop thread. No new icon work while idle.
    pub fn tick(&mut self, signal: nus_render::Color, reduced: bool, focused: bool) {
        if crate::background_check::enabled() { return; }
        if self.quitting {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let Some(mtm) = objc2::MainThreadMarker::new() else {
                return;
            };
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            if crate::app_icon::mercury() {
                let revision = crate::mercury::presentation_revision();
                if self.mercury_motion.is_none() || revision != self.mercury_revision {
                    self.launch = None;
                    self.stop();
                    self.mercury_motion = None; // Stop the old timer before sampling its visible icon.
                    self.mercury_revision = revision;
                    self.mercury_motion = Some(mercury_motion::Mercury::new(reduced, true, signal));
                }
                if let Some(motion) = &mut self.mercury_motion { motion.update(reduced, signal); }
                return;
            }
            if self.mercury_motion.take().is_some(){self.shown=None;}
            if self.signal != Some(signal) {
                let worker = self.renderer.get_or_insert_with(Renderer::new);
                let _ = worker.send.send(signal);
                self.signal = Some(signal);
            }
            if let Some(worker) = &self.renderer {
                for (palette, frames) in worker.receive.try_iter() {
                    if palette != signal {
                        continue;
                    }
                    let first = self.images.is_empty();
                    self.images = frames.iter().map(|png| image(png)).collect();
                    self.shown = None;
                    if let Some(launch) = &mut self.launch {
                        launch.update(&self.images, palette, reduced);
                    }
                    if first {
                        register_bundle();
                    }
                    // Theme rasterization must never restart the launch sequence.
                }
            }
            if self.images.is_empty() {
                return;
            }
            if let Some(launch) = &mut self.launch {
                // The launch timer owns the tile until its final visible frame.
                // The idle updater must not reset it to Newsreader each tick.
                if launch.update(&self.images, launch.signal(), reduced) {
                    return;
                }
                self.launch = None;
                self.shown = None;
            }
            let mut face = self
                .cycle
                .tick(crate::clock::now(), reduced, app.isActive());
            if !self.cycle.active() {
                face=crate::app_icon::face();
                self.stop();
            }
            if self.shown != Some(face) {
                unsafe {
                    app.setApplicationIconImage(Some(&self.images[face as usize]));
                }
                self.shown = Some(face);
                tracing::debug!("dock face: {}", face.name());
                trace("frame", Some(face), signal);
            }
        }
        #[cfg(target_os = "linux")]
        if self.signal != Some(signal) || self.mercury_seen != crate::app_icon::mercury() || self.icon_seen!=Some(crate::app_icon::selected()) {
            self.icon_seen=Some(crate::app_icon::selected());
            self.mercury_seen=crate::app_icon::mercury();
            self.signal = Some(signal);
            self.publisher
                .get_or_insert_with(linux::Publisher::new)
                .update(signal);
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        self.desktop.tick(signal, reduced, focused);
        let _ = focused;
    }

    /// Existing completion notifications may request one informational bounce.
    /// Never steal focus or repeatedly restart for a burst of completions.
    pub fn attention(
        &mut self,
        window: &std::sync::Arc<winit::window::Window>,
        reduced: bool,
        focused: bool,
    ) {
        if crate::background_check::enabled() { return; }
        if self.quitting {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let Some(mtm) = objc2::MainThreadMarker::new() else {
                return;
            };
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            if self.images.is_empty()
                || !self
                    .cycle
                    .begin(crate::clock::now(), reduced, app.isActive())
            {
                return;
            }
            if let Some(request) = self.request.take() {
                app.cancelUserAttentionRequest(request);
            }
            self.request = Some(app.requestUserAttention(
                objc2_app_kit::NSRequestUserAttentionType::InformationalRequest,
            ));
            trace("attention", None, self.signal.unwrap_or([0.0; 4]));
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        self.desktop.begin(window, reduced, focused);
        let _ = (window, focused);
    }

    #[cfg(target_os = "macos")]
    fn stop(&mut self) {
        self.cycle.stop();
        if let Some(request) = self.request.take() {
            trace("attention-ended", None, self.signal.unwrap_or([0.0; 4]));
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                objc2_app_kit::NSApplication::sharedApplication(mtm)
                    .cancelUserAttentionRequest(request);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "dock_launch.rs"]
mod launch;

/// Service only the native run loop while awaiting the login shell, before
/// winit's event loop exists. No UI or AppKit work is moved to a worker thread.
#[cfg(target_os = "macos")]
pub fn pump_launch() {
    launch::pump();
}

/// Give directly launched development builds a valid Launch Services identity.
/// Stage Manager and system badges use the signed, multi-resolution bundle icon.
/// Finder custom-icon metadata fails strict signing: never mutate it at runtime.
#[cfg(target_os = "macos")]
fn register_bundle() {
    use objc2_foundation::{NSString, NSURL};
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(bundle) = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
    else {
        return;
    };
    let path = NSString::from_str(&bundle.to_string_lossy());
    // A directly launched development bundle still needs a Launch Services identity.
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        #[link(name = "CoreServices", kind = "framework")]
        extern "C" {
            fn LSRegisterURL(url: *const std::ffi::c_void, update: bool) -> i32;
        }
        let url = NSURL::fileURLWithPath_isDirectory(&path, true);
        unsafe {
            let status = LSRegisterURL((&*url as *const NSURL).cast(), true);
            if status != 0 {
                tracing::warn!("register app icon: Launch Services {status}");
            }
        }
    });
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    trace("bundle", None, nus_render::theme::signal::RED);
    if std::env::var_os("NUS_SHOT").is_some() {
        if let Some(dir) = std::env::var_os("NUS_DOCK_TRACE").map(std::path::PathBuf::from) {
            if let Some(data) = workspace.iconForFile(&path).TIFFRepresentation() {
                let _ = std::fs::write(dir.join("workspace.tiff"), data.to_vec());
            }
        }
    }
}

/// Isolated native checks read back AppKit's actual image, not just our raster.
#[cfg(target_os = "macos")]
fn trace(event: &str, face: Option<Face>, signal: Color) {
    if std::env::var_os("NUS_SHOT").is_none() {
        return;
    }
    let Some(dir) = std::env::var_os("NUS_DOCK_TRACE").map(std::path::PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let launched =
        unsafe { objc2_app_kit::NSRunningApplication::currentApplication().isFinishedLaunching() };
    let row = serde_json::json!({"event":event,"face":face.map(Face::name),"signal":signal,"ms":ms,"native_launch_finished":launched});
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("events.jsonl"))
    {
        let _ = writeln!(file, "{row}");
    }
    if let Some(mtm) = objc2::MainThreadMarker::new().filter(|_| face.is_some() || event.starts_with("mercury")) {
        if let Some(data) = objc2_app_kit::NSApplication::sharedApplication(mtm)
            .applicationIconImage()
            .and_then(|img| img.TIFFRepresentation())
        {
            let _ = std::fs::write(
                dir.join(format!("{ms}-{}.tiff", face.map(|f| (f as usize).to_string()).unwrap_or_else(|| event.into()))),
                data.to_vec(),
            );
        }
    }
}

#[cfg(any(target_os = "linux", test))]
#[path = "dock_linux.rs"]
mod linux;

#[cfg(target_os = "macos")]
fn image(png: &[u8]) -> objc2::rc::Retained<objc2_app_kit::NSImage> {
    use objc2::AnyThread;
    let data = objc2_foundation::NSData::with_bytes(png);
    let image = objc2_app_kit::NSImage::initWithData(objc2_app_kit::NSImage::alloc(), &data)
        .expect("generated Dock PNG");
    image.setSize(objc2_foundation::NSSize::new(128.0, 128.0));
    image
}

/// Rasterization stays off the UI thread; rapid theme previews coalesce.
#[cfg(target_os = "macos")]
struct Renderer {
    send: std::sync::mpsc::Sender<Color>,
    receive: std::sync::mpsc::Receiver<(Color, Vec<Vec<u8>>)>,
}
#[cfg(target_os = "macos")]
impl Renderer {
    fn new() -> Self {
        let (send, jobs) = std::sync::mpsc::channel();
        let (results, receive) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("dock artwork".into())
            .spawn(move || {
                let fields: Vec<_> = Face::ALL
                    .into_iter()
                    .map(|f| dock_icon::Field::new(256, f))
                    .collect();
                while let Ok(mut signal) = jobs.recv() {
                    for newer in jobs.try_iter() {
                        signal = newer;
                    }
                    let frames = fields
                        .iter()
                        .map(|f| nus_render::icon::png(&f.frame(signal), 256, 256))
                        .collect();
                    if results.send((signal, frames)).is_err() {
                        break;
                    }
                }
            })
            .expect("dock renderer thread");
        Self { send, receive }
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        self.stop();
    }
}

#[cfg(target_os = "macos")]
#[path = "dock_mercury.rs"]
mod mercury_motion;
