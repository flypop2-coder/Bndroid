//! CPU-backed EGL surfaces for Android apps. The loader discovers this
//! library through the vendor namespace. No host GPU context is shared.
mod config;
mod egl;
mod gl;
mod window;

use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
    thread::ThreadId,
};
use window::Window;

const DISPLAY: usize = 1;
const CONFIG: usize = 2;
const RGB: usize = 3;
const CONFIGS: [usize; 2] = [CONFIG, RGB];
const MAX_OBJECTS: usize = 32;
const MAX_DIM: i32 = 4096;
const MAX_PIXELS: usize = 8 * 1024 * 1024;
const SUCCESS: i32 = 0x3000;
const NOT_INITIALIZED: i32 = 0x3001;
const BAD_ACCESS: i32 = 0x3002;
const BAD_ALLOC: i32 = 0x3003;
const BAD_ATTRIBUTE: i32 = 0x3004;
const BAD_CONFIG: i32 = 0x3005;
const BAD_CONTEXT: i32 = 0x3006;
const BAD_DISPLAY: i32 = 0x3008;
const BAD_MATCH: i32 = 0x3009;
const BAD_WINDOW: i32 = 0x300b;
const BAD_PARAMETER: i32 = 0x300c;
const BAD_SURFACE: i32 = 0x300d;
const NONE: i32 = 0x3038;
const ES_API: u32 = 0x30a0;

thread_local! {
    // Android's emulated TLS expands const! into a runtime initializer.
    #[cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]
    static LAST_ERROR: Cell<i32> = const { Cell::new(SUCCESS) };
    #[cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]
    static CLIENT: Client = const { Client(Cell::new(None)) };
}

fn fail<T: Default>(error: i32) -> T {
    LAST_ERROR.set(error);
    T::default()
}

fn run<T: Default>(call: impl FnOnce() -> Result<T, i32>) -> T {
    call().unwrap_or_else(fail)
}

// Keep the owner here so TLS teardown need not recreate the thread handle.
struct Client(Cell<Option<ThreadId>>);
impl Drop for Client {
    fn drop(&mut self) {
        if let Some(owner) = self.0.take() {
            lock().release(owner);
        }
    }
}

struct Context {
    config: usize,
    version: i32,
    gl: gl::State,
    binding: Option<Binding>,
    retired: bool,
}
#[derive(Clone, Copy)]
struct Binding {
    owner: ThreadId,
    draw: usize,
    read: usize,
}
type Frame = (Vec<[u8; 4]>, Vec<u16>);
struct Surface {
    config: usize,
    depth: Vec<u16>,
    width: i32,
    height: i32,
    pixels: Vec<[u8; 4]>,
    window: Option<Window>,
    interval: i32,
    posted: Option<std::time::Instant>,
    presenting: bool,
    retired: bool,
}
struct Display {
    initialized: bool,
    next: usize,
    contexts: BTreeMap<usize, Context>,
    surfaces: BTreeMap<usize, Surface>,
}

static STATE: Mutex<Display> = Mutex::new(Display {
    initialized: false,
    next: 16,
    contexts: BTreeMap::new(),
    surfaces: BTreeMap::new(),
});

fn lock() -> MutexGuard<'static, Display> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn display(id: usize) -> Result<MutexGuard<'static, Display>, i32> {
    if id != DISPLAY {
        return Err(BAD_DISPLAY);
    }
    let display = lock();
    if !display.initialized {
        return Err(NOT_INITIALIZED);
    }
    Ok(display)
}

impl Display {
    fn allocate(&mut self) -> Result<usize, i32> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or(BAD_ALLOC)?;
        Ok(id)
    }
    fn bound(&self, thread: ThreadId) -> Option<(usize, Binding)> {
        self.contexts
            .iter()
            .find_map(|(&id, c)| c.binding.filter(|b| b.owner == thread).map(|b| (id, b)))
    }
    fn release(&mut self, thread: ThreadId) {
        if let Some((id, _)) = self.bound(thread) {
            self.contexts.get_mut(&id).unwrap().binding = None;
            self.collect();
        }
    }
    fn collect(&mut self) {
        self.contexts
            .retain(|_, c| !c.retired || c.binding.is_some());
        self.surfaces.retain(|id, s| {
            !s.retired
                || self
                    .contexts
                    .values()
                    .any(|c| c.binding.is_some_and(|b| b.draw == *id || b.read == *id))
        });
    }
    // Keep contexts, programs and textures alive across an Android layout
    // change. Resize only the default framebuffer and its depth attachment.
    fn sync_window(&mut self, id: usize) -> Result<(), i32> {
        let surface = self.surfaces.get(&id).ok_or(BAD_SURFACE)?;
        if let Some(window) = &surface.window {
            let (width, height) = window.dimensions();
            if (surface.width, surface.height) != (width, height) {
                self.resize(id, width, height)?;
            }
        }
        Ok(())
    }

    fn resize(&mut self, id: usize, width: i32, height: i32) -> Result<(), i32> {
        let surface = self.surfaces.get(&id).ok_or(BAD_SURFACE)?;
        if surface.presenting {
            return Err(BAD_ACCESS);
        }
        if width <= 0 || height <= 0 {
            return Err(BAD_PARAMETER);
        }
        let (pixels, depth) = self.allocate_frame(surface.config, width, height, Some(id))?;
        let surface = self.surfaces.get_mut(&id).unwrap();
        surface.pixels = pixels;
        surface.depth = depth;
        surface.width = width;
        surface.height = height;
        Ok(())
    }

    fn allocate_frame(
        &self,
        config: usize,
        width: i32,
        height: i32,
        replacing: Option<usize>,
    ) -> Result<Frame, i32> {
        if !(0..=MAX_DIM).contains(&width) || !(0..=MAX_DIM).contains(&height) {
            return Err(BAD_PARAMETER);
        }
        let count = width as usize * height as usize;
        let total: usize = self
            .surfaces
            .iter()
            .filter(|(id, _)| Some(**id) != replacing)
            .map(|(_, s)| s.width as usize * s.height as usize)
            .sum();
        if count > MAX_PIXELS || total + count > 2 * MAX_PIXELS {
            return Err(BAD_ALLOC);
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(count).map_err(|_| BAD_ALLOC)?;
        pixels.resize(count, [0, 0, 0, if config == RGB { 255 } else { 0 }]);
        let mut depth = Vec::new();
        depth.try_reserve_exact(count).map_err(|_| BAD_ALLOC)?;
        depth.resize(count, u16::MAX);
        Ok((pixels, depth))
    }

    fn create_surface(
        &mut self,
        config: usize,
        width: i32,
        height: i32,
        window: Option<Window>,
    ) -> Result<usize, i32> {
        if self.surfaces.len() >= MAX_OBJECTS {
            return Err(BAD_ALLOC);
        }
        let (pixels, depth) = self.allocate_frame(config, width, height, None)?;
        let id = self.allocate()?;
        self.surfaces.insert(
            id,
            Surface {
                config,
                depth,
                width,
                height,
                window,
                pixels,
                interval: 1,
                posted: None,
                presenting: false,
                retired: false,
            },
        );
        Ok(id)
    }
    fn make_current(&mut self, id: usize, draw: usize, read: usize) -> Result<u32, i32> {
        let owner = std::thread::current().id();
        if id == 0 && draw == 0 && read == 0 {
            self.release(owner);
            return Ok(1);
        }
        if id == 0 || draw == 0 || read == 0 {
            return Err(BAD_MATCH);
        }
        if self.contexts.get(&id).is_none_or(|c| c.retired) {
            return Err(BAD_CONTEXT);
        }
        for surface in [draw, read] {
            let target = self
                .surfaces
                .get(&surface)
                .filter(|s| !s.retired)
                .ok_or(BAD_SURFACE)?;
            if target.config != self.contexts[&id].config {
                return Err(BAD_MATCH);
            }
            if target.presenting {
                return Err(BAD_ACCESS);
            }
        }
        if self.contexts.iter().any(|(&other, c)| {
            c.binding.is_some_and(|b| {
                b.owner != owner
                    && (other == id
                        || [draw, read].contains(&b.draw)
                        || [draw, read].contains(&b.read))
            })
        }) {
            return Err(BAD_ACCESS);
        }
        CLIENT.with(|client| client.0.set(Some(owner)));
        self.release(owner);
        let context = self.contexts.get_mut(&id).unwrap();
        context.binding = Some(Binding { owner, draw, read });
        let surface = &self.surfaces[&draw];
        context.gl.initialize(surface.width, surface.height);
        Ok(1)
    }
}

#[test]
fn resize_keeps_surface_identity_and_rejects_bad_dimensions_atomically() {
    let mut display = Display {
        initialized: true,
        next: 16,
        contexts: BTreeMap::new(),
        surfaces: BTreeMap::new(),
    };
    let id = display.create_surface(RGB, 72, 138, None).unwrap();
    for height in [90, 138] {
        display.resize(id, 72, height).unwrap();
        let frame = &display.surfaces[&id];
        assert_eq!((frame.width, frame.height), (72, height));
        assert_eq!(frame.pixels.len(), (72 * height) as usize);
        assert!(frame.pixels.iter().all(|p| p[3] == 255));
        assert_eq!(frame.depth.len(), frame.pixels.len());
    }
    assert_eq!(display.resize(id, 72, 0), Err(BAD_PARAMETER));
    assert_eq!(display.resize(id, 4096, 4096), Err(BAD_ALLOC));
    display.surfaces.get_mut(&id).unwrap().presenting = true;
    assert_eq!(display.resize(id, 72, 90), Err(BAD_ACCESS));
    assert_eq!(display.surfaces[&id].height, 138);
}
