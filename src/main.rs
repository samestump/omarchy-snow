//! Snow on the wallpaper: a transparent layer above the background and below every window.

mod air;
mod render;
mod settings;
mod sim;
mod weather;

use khronos_egl as egl;
use render::Renderer;
use settings::Settings;
use sim::Sim;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::EventLoop,
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Proxy, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_output::*, wl_pointer::WlPointer, wl_seat::WlSeat, wl_surface::WlSurface},
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{PointerEvent, PointerEventKind, PointerHandler, cursor_shape::CursorShapeManager},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
};
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use wayland_egl::WlEglSurface;
use weather::Weather;

const BTN_LEFT: u32 = 0x110;

fn main() {
    // For the tuning window, which learns names, values and ranges from here.
    match std::env::args().nth(1).as_deref() {
        Some("settings") => return print!("{}", load_settings(&settings_file()).to_text()),
        Some("defaults") => return print!("{}", Settings::default().to_text()),
        _ => {}
    }
    let conn = Connection::connect_to_env().expect("no Wayland display");
    let (globals, queue) = registry_queue_init(&conn).expect("Wayland registry");
    let qh = queue.handle();
    let mut events = EventLoop::try_new().expect("event loop");
    WaylandSource::new(conn.clone(), queue).insert(events.handle()).expect("event loop");

    let file = settings_file();
    if let Err(e) = complete_settings(&file) {
        eprintln!("cannot write {}: {e}", file.display());
    }
    let settings = load_settings(&file);
    let mut app = App {
        settings,
        weather: Weather::new(&settings, seed()),
        file,
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh).expect("wl_compositor"),
        layers: LayerShell::bind(&globals, &qh).expect("wlr-layer-shell"),
        cursors: CursorShapeManager::bind(&globals, &qh).ok(),
        pointer: None,
        hypr: Hypr::from_env(),
        gpu: Gpu::new(&conn),
        screens: vec![],
        checked: Instant::now(),
        reloaded: Instant::now(),
        qh,
    };
    loop {
        let now = Instant::now();
        let wait = app.screens.iter().filter(|s| s.ready).map(|s| s.next.saturating_duration_since(now)).min();
        events.dispatch(wait, &mut app).expect("Wayland connection");
        app.draw_due();
    }
}

/// Outside the plugin folder: the shell restarts the plugin when anything in there changes.
fn settings_file() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".config");
    config.unwrap_or_else(home).join("omarchy-snow.conf")
}

fn seed() -> u32 {
    std::time::UNIX_EPOCH.elapsed().map_or(1, |t| t.subsec_nanos())
}

/// Adds the settings the file lacks, all of them if there is no file, and leaves the rest of it alone.
fn complete_settings(file: &Path) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        text => text?,
    };
    let missing = Settings::missing(&text);
    if missing.is_empty() {
        return Ok(());
    }
    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
    file.write_all((gap.to_owned() + &missing).as_bytes())
}

fn load_settings(file: &Path) -> Settings {
    std::fs::read_to_string(file).map_or_else(|_| Settings::default(), |text| Settings::parse(&text))
}

/// Requests to Hyprland. Under another compositor there is only no wind from the mouse.
struct Hypr(Option<PathBuf>);

impl Hypr {
    fn from_env() -> Self {
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let instance = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE");
        Hypr(dir.zip(instance).map(|(d, i)| d.join("hypr").join(i).join(".socket.sock")))
    }

    fn ask(&self, request: &str) -> Option<String> {
        let mut socket = UnixStream::connect(self.0.as_ref()?).ok()?;
        socket.set_read_timeout(Some(Duration::from_millis(50))).ok()?;
        socket.write_all(request.as_bytes()).ok()?;
        let mut reply = String::new();
        socket.read_to_string(&mut reply).ok()?;
        Some(reply)
    }

    fn cursor(&self) -> Option<(f32, f32)> {
        parse_pair(&self.ask("cursorpos")?)
    }

    fn locked(&self) -> bool {
        self.ask("locked").is_some_and(|r| r.trim() == "true")
    }

    /// Global position of the focused window if it is fullscreen.
    fn fullscreen(&self) -> Option<(f32, f32)> {
        parse_fullscreen(&self.ask("activewindow")?)
    }

    fn over_window(&self, at: (f32, f32)) -> bool {
        let replies = self.ask("clients").zip(self.ask("monitors"));
        replies.is_some_and(|(clients, monitors)| parse_over_window(&clients, &monitors, at))
    }

    fn buried(&self) -> bool {
        self.ask("layers").is_some_and(|r| parse_buried(&r))
    }
}

fn parse_pair(s: &str) -> Option<(f32, f32)> {
    let (x, y) = s.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn field<'a>(window: &'a str, name: &str) -> Option<&'a str> {
    window.lines().find_map(|l| l.strip_prefix('\t')?.strip_prefix(name))
}

fn parse_fullscreen(window: &str) -> Option<(f32, f32)> {
    // 2 is real fullscreen; 1 is maximized, which leaves gaps with snow in them.
    (field(window, "fullscreen: ")? == "2").then(|| parse_pair(field(window, "at: ")?)).flatten()
}

fn parse_over_window(clients: &str, monitors: &str, (x, y): (f32, f32)) -> bool {
    // A window's own `visible` is 1 on a hidden workspace too.
    let shown = |workspace| {
        monitors.split("\n\n").any(|m| {
            ["active workspace: ", "special workspace: "].iter().any(|kind| field(m, kind) == Some(workspace))
        })
    };
    clients.split("\n\n").filter(|w| field(w, "workspace: ").is_some_and(shown)).any(|w| {
        let pair = |name| field(w, name).and_then(parse_pair);
        pair("at: ")
            .zip(pair("size: "))
            .is_some_and(|((l, t), (w, h))| x >= l && x < l + w && y >= t && y < t + h)
    })
}

/// The shell's click catcher, which it adds under a video wallpaper, lies above the snow.
fn parse_buried(layers: &str) -> bool {
    // Within a level the later layer is the upper one.
    layers.split("Layer level ").any(|level| {
        level
            .rfind("namespace: omarchy-snow,")
            .is_some_and(|at| level[at..].contains("namespace: omarchy-background,"))
    })
}

struct Gpu {
    egl: egl::Instance<egl::Static>,
    display: egl::Display,
    config: egl::Config,
    context: egl::Context,
    renderer: Option<Renderer>,
}

impl Gpu {
    fn new(conn: &Connection) -> Self {
        let egl = egl::Instance::new(egl::Static);
        // SAFETY: the connection outlives the display, both live until the process exits.
        let display = unsafe { egl.get_display(conn.backend().display_ptr().cast()) }.expect("EGL display");
        egl.initialize(display).expect("EGL");
        egl.bind_api(egl::OPENGL_ES_API).expect("OpenGL ES");
        let attribs = [
            [egl::RED_SIZE, 8],
            [egl::GREEN_SIZE, 8],
            [egl::BLUE_SIZE, 8],
            [egl::ALPHA_SIZE, 8],
            [egl::RENDERABLE_TYPE, egl::OPENGL_ES3_BIT],
            [egl::NONE, egl::NONE],
        ];
        let config = egl.choose_first_config(display, attribs.as_flattened()).expect("EGL config").expect("EGL config");
        let context = egl
            .create_context(display, config, None, &[egl::CONTEXT_CLIENT_VERSION, 3, egl::NONE])
            .expect("OpenGL ES 3");
        Gpu { egl, display, config, context, renderer: None }
    }

    fn surface(&self, window: &WlEglSurface) -> egl::Surface {
        // SAFETY: Screen keeps the window alive for as long as the surface.
        unsafe { self.egl.create_window_surface(self.display, self.config, window.ptr() as _, None) }
            .expect("EGL surface")
    }

    fn draw(&mut self, screen: &Screen, canvas: &Canvas) {
        let surface = Some(canvas.surface);
        self.egl.make_current(self.display, surface, surface, Some(self.context)).expect("EGL");
        // The frame callback paces us; waiting for vsync here would block every other screen.
        let _ = self.egl.swap_interval(self.display, 0);
        let renderer = self.renderer.get_or_insert_with(|| {
            // SAFETY: the context was made current above.
            Renderer::new(unsafe {
                glow::Context::from_loader_function(|name| {
                    self.egl.get_proc_address(name).map_or(std::ptr::null(), |f| f as *const _)
                })
            })
        });
        let (w, h) = screen.pixels();
        renderer.draw(&canvas.sim, w, h);
        self.egl.swap_buffers(self.display, canvas.surface).expect("EGL swap");
    }
}

/// What exists once the compositor has told a screen its size.
struct Canvas {
    sim: Sim,
    window: WlEglSurface,
    surface: egl::Surface,
}

struct Screen {
    output: WlOutput,
    layer: LayerSurface,
    size: (i32, i32),
    scale: i32,
    canvas: Option<Canvas>,
    /// The compositor wants a new frame, due at `next`.
    ready: bool,
    next: Instant,
    last: Instant,
    paused: bool,
    solid: Vec<[i32; 4]>,
}

impl Screen {
    fn pixels(&self) -> (i32, i32) {
        (self.size.0 * self.scale, self.size.1 * self.scale)
    }
}

struct App {
    /// From the file, with the weather of the moment.
    settings: Settings,
    weather: Weather,
    file: PathBuf,
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    layers: LayerShell,
    cursors: Option<CursorShapeManager>,
    pointer: Option<WlPointer>,
    hypr: Hypr,
    gpu: Gpu,
    screens: Vec<Screen>,
    checked: Instant,
    reloaded: Instant,
    qh: QueueHandle<App>,
}

impl App {
    fn draw_due(&mut self) {
        let now = Instant::now();
        if !self.screens.iter().any(|s| s.ready && s.next <= now) {
            return;
        }
        if now - self.checked > Duration::from_secs(1) {
            self.checked = now;
            self.check_visibility();
        }
        // Often enough to follow a slider.
        let passed = now - self.reloaded;
        if passed > Duration::from_millis(200) {
            self.reloaded = now;
            self.reload_settings(passed.as_secs_f32());
        }
        let Settings { mouse_wind, through_windows, .. } = self.settings;
        let cursor = if mouse_wind { self.hypr.cursor() } else { None };
        let cursor = cursor.filter(|at| through_windows || !self.hypr.over_window(*at));
        for i in 0..self.screens.len() {
            let origin = self.origin(&self.screens[i].output);
            let s = &mut self.screens[i];
            if !s.ready || s.next > now {
                continue;
            }
            if s.paused {
                s.next = now + Duration::from_secs(1);
                continue;
            }
            let Some(mut canvas) = s.canvas.take() else { continue };
            let sim = &mut canvas.sim;
            // Snow that fell while nobody could see it still counts.
            let passed = (now - s.last).as_secs_f32();
            sim.grow(passed);
            sim.step(passed.min(0.1), cursor.map(|(x, y)| (x - origin.0, y - origin.1)));
            let active = sim.active();
            s.last = now;
            // A little early, so that the frame callback after next is not missed.
            s.next = now + Duration::from_millis(if active { 14 } else { 31 });
            s.ready = false;

            let surface = s.layer.wl_surface();
            let solid = sim.solid_rects();
            // Not while a ball is in hand: the mouse must not lose the surface halfway.
            if !sim.holding() && solid != s.solid {
                set_input(&self.compositor, surface, &solid);
                s.solid = solid;
            }
            surface.frame(&self.qh, FrameCallbackData(surface.clone()));
            self.gpu.draw(s, &canvas);
            s.canvas = Some(canvas);
        }
    }

    fn reload_settings(&mut self, passed: f32) {
        let settings = self.weather.apply(load_settings(&self.file), passed);
        if settings != self.settings {
            self.settings = settings;
            for canvas in self.screens.iter_mut().filter_map(|s| s.canvas.as_mut()) {
                canvas.sim.apply(settings);
            }
        }
    }

    /// Nothing is drawn behind a lock screen or a fullscreen window, and nothing may lie between snow and mouse.
    // shortcut: only the focused window counts as fullscreen, compare all clients if several monitors need it.
    fn check_visibility(&mut self) {
        let locked = self.hypr.locked();
        let full = self.hypr.fullscreen();
        let buried = self.hypr.buried();
        for i in 0..self.screens.len() {
            let (x, y) = self.origin(&self.screens[i].output);
            let s = &mut self.screens[i];
            let (w, h) = (s.size.0 as f32, s.size.1 as f32);
            let covered = full.is_some_and(|(fx, fy)| fx >= x && fx < x + w && fy >= y && fy < y + h);
            s.paused = locked || covered;
            if buried {
                // Coming back to a level puts a layer on top of it.
                for level in [Layer::Background, Layer::Bottom] {
                    s.layer.set_layer(level);
                    s.layer.commit();
                }
            }
        }
    }

    fn origin(&self, output: &WlOutput) -> (f32, f32) {
        let at = self.outputs.info(output).and_then(|i| i.logical_position).unwrap_or_default();
        (at.0 as f32, at.1 as f32)
    }

    fn remove(&mut self, gone: impl Fn(&Screen) -> bool) {
        let Some(i) = self.screens.iter().position(gone) else { return };
        if let Some(c) = self.screens.remove(i).canvas {
            let _ = self.gpu.egl.make_current(self.gpu.display, None, None, None);
            let _ = self.gpu.egl.destroy_surface(self.gpu.display, c.surface);
        }
    }

    fn screen(&mut self, surface: &WlSurface) -> Option<&mut Screen> {
        self.screens.iter_mut().find(|s| s.layer.wl_surface() == surface)
    }
}

fn set_input(compositor: &CompositorState, surface: &WlSurface, rects: &[[i32; 4]]) {
    let region = Region::new(compositor).expect("wl_region");
    for [x, y, w, h] in rects {
        region.add(*x, *y, *w, *h);
    }
    surface.set_input_region(Some(region.wl_region()));
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: WlOutput) {
        let surface = self.compositor.create_surface(qh);
        set_input(&self.compositor, &surface, &[]);
        let layer = self.layers.create_layer_surface(qh, surface, Layer::Bottom, Some("omarchy-snow"), Some(&output));
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.commit();
        let now = Instant::now();
        self.screens.push(Screen {
            scale: self.outputs.info(&output).map_or(1, |i| i.scale_factor),
            output,
            layer,
            size: (0, 0),
            canvas: None,
            ready: false,
            next: now,
            last: now,
            paused: false,
            solid: vec![],
        });
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: WlOutput) {
        self.remove(|s| s.output == output);
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.remove(|s| s.layer == *layer);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let Some(s) = self.screens.iter_mut().find(|s| s.layer == *layer) else { return };
        let size = (configure.new_size.0 as i32, configure.new_size.1 as i32);
        if size.0 <= 0 || size.1 <= 0 || (size == s.size && s.canvas.is_some()) {
            return;
        }
        s.size = size;
        let (w, h) = s.pixels();
        s.layer.wl_surface().set_buffer_scale(s.scale);
        // A new size starts the snow over: the old drifts do not fit it.
        let mut sim = Sim::new(size.0 as f32, size.1 as f32, seed());
        sim.apply(self.settings);
        if let Some(c) = &mut s.canvas {
            c.window.resize(w, h, 0, 0);
            c.sim = sim;
        } else {
            let window = WlEglSurface::new(s.layer.wl_surface().id(), w, h).expect("EGL window");
            let surface = self.gpu.surface(&window);
            s.canvas = Some(Canvas { sim, window, surface });
            s.ready = true;
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, scale: i32) {
        let Some(s) = self.screen(surface) else { return };
        s.scale = scale;
        surface.set_buffer_scale(scale);
        let (w, h) = s.pixels();
        if let Some(c) = &s.canvas {
            c.window.resize(w, h, 0, 0);
        }
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        if let Some(s) = self.screen(surface) {
            s.ready = true;
        }
    }

    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: Transform) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: WlSeat, capability: Capability) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }

    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat, capability: Capability) {
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, pointer: &WlPointer, events: &[PointerEvent]) {
        for event in events {
            if let (PointerEventKind::Enter { serial }, Some(cursors)) = (&event.kind, &self.cursors) {
                let device = cursors.get_shape_device(pointer, qh);
                device.set_shape(*serial, Shape::Grab);
                device.destroy();
            }
            let Some(s) = self.screen(&event.surface) else { continue };
            let Some(canvas) = &mut s.canvas else { continue };
            let (x, y) = (event.position.0 as f32, event.position.1 as f32);
            match event.kind {
                PointerEventKind::Motion { .. } => canvas.sim.drag(x, y),
                PointerEventKind::Press { button: BTN_LEFT, .. } => canvas.sim.press(x, y),
                PointerEventKind::Release { button: BTN_LEFT, .. } | PointerEventKind::Leave { .. } => {
                    canvas.sim.release()
                }
                _ => {}
            }
        }
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
delegate_dispatch2!(App);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyprland_replies_are_understood() {
        assert_eq!(parse_pair("742, 1936"), Some((742.0, 1936.0)));
        assert_eq!(parse_pair("unknown request"), None);
        let window = |mode| format!("Window 55e -> a\nfullscreen: 2:\n\tat: 480,1350\n\tfullscreen: {mode}\n\tfullscreenClient: 2\n");
        assert_eq!(parse_fullscreen(&window(2)), Some((480.0, 1350.0)));
        assert_eq!(parse_fullscreen(&window(1)), None);
        assert_eq!(parse_fullscreen("Invalid"), None);
        let client = |x, workspace| format!("Window 55e -> a:\n\tat: {x},20\n\tsize: 100,50\n\tworkspace: {workspace}\n\n");
        let clients = client(10, "1 (1)") + &client(500, "2 (2)") + &client(900, "-98 (special:magic)");
        let monitors = |special| format!("Monitor a (ID 0):\n\tactive workspace: 2 (2)\n\tspecial workspace: {special}\n\n");
        let over = |x, special| parse_over_window(&clients, &monitors(special), (x, 40.0));
        assert!(over(599.0, " ()") && !over(600.0, " ()") && !over(50.0, " ()"));
        assert!(over(950.0, "-98 (special:magic)") && !over(950.0, " ()"));
        let layer = |name| format!("\t\tLayer 5618: xywh: 0 0 1440 960, a: 1, namespace: {name}, pid: 1\n");
        let (snow, clicks) = (layer("omarchy-snow"), layer("omarchy-background"));
        assert!(parse_buried(&format!("\tLayer level 1 (bottom):\n{snow}{clicks}")));
        assert!(!parse_buried(&format!("\tLayer level 1 (bottom):\n{clicks}{snow}")));
        assert!(!parse_buried(&format!("\tLayer level 1 (bottom):\n{snow}\tLayer level 2 (top):\n{clicks}")));
    }
}
