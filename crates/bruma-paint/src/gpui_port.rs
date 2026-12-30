//! The part of a platform that GPUI needs to paint inside a view of Bruma.
//!
//! GPUI expects to own the app: its run loop, its windows and its events. Here all of that stays with AppKit, and GPUI
//! only gets a layer to show its pictures, the text of the system and a clock that stops when there is nothing new.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use futures_channel::oneshot;
use gpui::*;
use gpui_platform_apple::{AppleDispatcher, AppleTextSystem};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSView;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::*;
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRunLoop, NSRunLoopCommonModes, NSSize};
use objc2_quartz_core::{CADisplayLink, CALayer, CATransaction, kCAGravityTopLeft};
use raw_window_handle as raw;

use crate::pixels::{Pixels as Buffer, Stamps};

type Frame = Box<dyn FnMut(RequestFrameOptions)>;
type Resize = Box<dyn FnMut(Size<Pixels>, f32)>;

pub struct Surface {
    layer: Retained<CALayer>,
    stamps: Arc<Stamps>,
    size: Cell<Size<Pixels>>,
    scale: Cell<f32>,
    link: OnceCell<Retained<CADisplayLink>>,
    wanted: Cell<bool>,
    /// The last picture. The layer has the same one, so it is only once in memory.
    image: RefCell<Option<CFRetained<CGImage>>>,
    /// How many pictures the screen got.
    painted: Cell<usize>,
    on_frame: RefCell<Option<Frame>>,
    on_resize: RefCell<Option<Resize>>,
}

impl Surface {
    fn wake(&self) {
        self.wanted.set(true);
        if let Some(link) = self.link.get() {
            link.setPaused(false);
        }
    }

    fn tick(&self) {
        self.wanted.set(false);
        self.paint(RequestFrameOptions::default());
        if !self.wanted.get()
            && let Some(link) = self.link.get()
        {
            link.setPaused(true);
        }
    }

    /// GPUI takes the callback out while it runs, so a frame inside another one is lost instead of a panic.
    fn paint(&self, options: RequestFrameOptions) {
        let Some(mut frame) = self.on_frame.take() else {
            return;
        };
        frame(options);
        self.on_frame.replace(Some(frame));
    }

    fn fit(&self, size: NSSize, scale: f64) {
        let new = gpui::size(px(size.width as f32), px(size.height as f32));
        if (self.size.get(), self.scale.get()) == (new, scale as f32)
            || size.width < 1.0
            || size.height < 1.0
        {
            return;
        }
        self.size.set(new);
        self.scale.set(scale as f32);
        if let Some(mut resize) = self.on_resize.take() {
            resize(new, scale as f32);
            self.on_resize.replace(Some(resize));
        }
        // Now, so that it goes to the screen together with the new frame of the view.
        self.paint(RequestFrameOptions {
            require_presentation: true,
            ..Default::default()
        });
    }

    fn show(&self, scene: &Scene) {
        let size = self.size.get().to_device_pixels(self.scale.get());
        let Some(image) = rasterize(size, scene, &self.stamps) else {
            return;
        };
        self.stamps.trim(scene);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        // SAFETY: a layer shows an image.
        unsafe { self.layer.setContents(Some((*image).as_ref())) };
        CATransaction::commit();
        self.image.replace(Some(image));
        self.painted.set(self.painted.get() + 1);
    }
}

/// Renders a GPUI scene at device resolution, without a window or display link.
pub fn rasterize(
    size: Size<DevicePixels>,
    scene: &Scene,
    stamps: &Stamps,
) -> Option<CFRetained<CGImage>> {
    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    // SAFETY: Core Graphics makes the memory, with 4 bytes for each pixel, and keeps it while the context lives.
    unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB));
        let info = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
        let context = CGBitmapContextCreate(
            std::ptr::null_mut(),
            width,
            height,
            8,
            0,
            space.as_deref(),
            info,
        )?;
        let row = CGBitmapContextGetBytesPerRow(Some(&context));
        let data = CGBitmapContextGetData(Some(&context)).cast::<u8>();
        let data = std::slice::from_raw_parts_mut(data, row * height);
        Buffer {
            width,
            height,
            row,
            data,
        }
        .paint(scene, stamps);
        CGBitmapContextCreateImage(Some(&context))
    }
}

pub struct Ivars {
    surface: Rc<Surface>,
}

define_class!(
    /// Shows what GPUI paints. It is not there for the mouse or for assistive apps.
    // SAFETY: NSView has no subclassing requirements, and `Canvas` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Canvas;

    unsafe impl NSObjectProtocol for Canvas {}

    impl Canvas {
        #[unsafe(method_id(makeBackingLayer))]
        fn make_layer(&self) -> Retained<CALayer> {
            self.ivars().surface.layer.clone()
        }

        #[unsafe(method(hitTest:))]
        fn hit(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.fit();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn scale_changed(&self) {
            self.fit();
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            self.fit();
            let surface = &self.ivars().surface;
            if self.window().is_none() || surface.link.get().is_some() {
                return;
            }
            // SAFETY: the view implements the action. The link keeps the view, which lives as long as the app.
            let link = unsafe { self.displayLinkWithTarget_selector(self, sel!(tick:)) };
            link.setPaused(!surface.wanted.get());
            // SAFETY: a mode of the system.
            unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
            let _ = surface.link.set(link);
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _link: &AnyObject) {
            self.ivars().surface.tick();
        }
    }
);

impl Canvas {
    fn new(surface: Rc<Surface>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { surface });
        // SAFETY: the signature of NSView's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.setWantsLayer(true);
        this
    }

    pub fn painted(&self) -> usize {
        self.ivars().surface.painted.get()
    }

    /// The color at `point` after every change until now, even in a window that nobody sees.
    pub fn color_at(&self, point: NSPoint) -> Option<[u8; 4]> {
        let surface = &self.ivars().surface;
        if surface.wanted.get() {
            surface.tick();
        }
        let image = surface.image.borrow();
        let bytes = CGDataProvider::data(CGImage::data_provider(image.as_deref()).as_deref())?;
        let scale = f64::from(surface.scale.get());
        let (x, y) = (point.x * scale, point.y * scale);
        let (columns, rows) = (
            CGImage::width(image.as_deref()),
            CGImage::height(image.as_deref()),
        );
        if !(0.0..columns as f64).contains(&x) || !(0.0..rows as f64).contains(&y) {
            return None;
        }
        let (x, y) = (x as usize, y as usize);
        let pixel = y * CGImage::bytes_per_row(image.as_deref()) + x * 4;
        let [b, g, r, a] = *bytes.to_vec().get(pixel..)?.first_chunk()?;
        Some([r, g, b, a])
    }

    fn fit(&self) {
        let Some(window) = self.window() else {
            return;
        };
        let scale = window.backingScaleFactor();
        if let Some(layer) = self.layer() {
            layer.setContentsScale(scale);
        }
        self.ivars().surface.fit(self.bounds().size, scale);
    }
}

/// A view of GPUI and the AppKit view that shows it.
pub struct Painted<V> {
    app: ApplicationHandle,
    root: Entity<V>,
    pub canvas: Retained<Canvas>,
}

impl<V: Render + Default> Painted<V> {
    pub fn new(assets: impl AssetSource, mtm: MainThreadMarker) -> Self {
        let layer = CALayer::new();
        // SAFETY: a constant of the system.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        let surface = Rc::new(Surface {
            layer,
            stamps: Arc::default(),
            size: Cell::new(size(px(1.0), px(1.0))),
            scale: Cell::new(1.0),
            link: OnceCell::new(),
            wanted: Cell::new(false),
            image: RefCell::default(),
            painted: Cell::new(0),
            on_frame: RefCell::new(None),
            on_resize: RefCell::new(None),
        });
        let dispatcher = Arc::new(AppleDispatcher::new());
        let port = Port {
            surface: Rc::downgrade(&surface),
            text: Arc::new(AppleTextSystem::new()),
            background: BackgroundExecutor::new(dispatcher.clone()),
            foreground: ForegroundExecutor::new(dispatcher),
        };
        let app = Application::with_platform(Rc::new(port))
            .with_assets(assets)
            .run_embedded(|_| {});
        let root = app.update(|cx| {
            let root = cx.new(|_| V::default());
            let shown = root.clone();
            cx.open_window(WindowOptions::default(), |_, _| shown)
                .detach();
            root
        });
        Self {
            app,
            root,
            canvas: Canvas::new(surface, mtm),
        }
    }

    /// Changes what there is to paint. The next frame shows it.
    pub fn change<R>(&self, change: impl FnOnce(&mut V) -> R) -> R {
        self.app.update(|cx| {
            self.root.update(cx, |root, cx| {
                cx.notify();
                change(root)
            })
        })
    }
}

struct Port {
    surface: Weak<Surface>,
    text: Arc<AppleTextSystem>,
    background: BackgroundExecutor,
    foreground: ForegroundExecutor,
}

/// The rest belongs to the app, so GPUI finds nothing there.
impl Platform for Port {
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo {
            os: OperatingSystem::Mac,
            target: PlatformTarget::Native,
        }
    }
    fn background_executor(&self) -> BackgroundExecutor {
        self.background.clone()
    }
    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground.clone()
    }
    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.text.clone()
    }
    fn run(&self, started: Box<dyn 'static + FnOnce()>) {
        started();
    }
    fn open_window(&self, _: AnyWindowHandle, _: WindowParams) -> Result<Box<dyn PlatformWindow>> {
        let surface = self
            .surface
            .upgrade()
            .ok_or_else(|| anyhow!("the view is gone"))?;
        Ok(Box::new(Guest(surface)))
    }
    fn window_appearance(&self) -> WindowAppearance {
        WindowAppearance::Light
    }
    fn quit(&self) {}
    fn restart(&self, _: Option<PathBuf>, _: Vec<OsString>) {}
    fn activate(&self, _: bool) {}
    fn hide(&self) {}
    fn hide_other_apps(&self) {}
    fn unhide_other_apps(&self) {}
    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        Vec::new()
    }
    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }
    fn on_displays_changed(&self, _: Box<dyn FnMut()>) {}
    fn active_window(&self) -> Option<AnyWindowHandle> {
        None
    }
    fn open_url(&self, _: &str) {}
    fn on_open_urls(&self, _: Box<dyn FnMut(Vec<String>)>) {}
    fn register_url_scheme(&self, _: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }
    fn prompt_for_paths(
        &self,
        _: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        oneshot::channel().1
    }
    fn prompt_for_new_path(
        &self,
        _: &Path,
        _: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        oneshot::channel().1
    }
    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }
    fn reveal_path(&self, _: &Path) {}
    fn open_with_system(&self, _: &Path) {}
    fn on_quit(&self, _: Box<dyn FnMut() -> bool>) {}
    fn on_reopen(&self, _: Box<dyn FnMut()>) {}
    fn on_system_sleep(&self, _: Box<dyn FnMut()>) {}
    fn on_system_wake(&self, _: Box<dyn FnMut()>) {}
    fn set_menus(&self, _: Vec<Menu>, _: &Keymap) {}
    fn set_dock_menu(&self, _: Vec<MenuItem>, _: &Keymap) {}
    fn on_app_menu_action(&self, _: Box<dyn FnMut(&dyn Action)>) {}
    fn on_will_open_app_menu(&self, _: Box<dyn FnMut()>) {}
    fn on_validate_app_menu_command(&self, _: Box<dyn FnMut(&dyn Action) -> bool>) {}
    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }
    fn on_thermal_state_change(&self, _: Box<dyn FnMut()>) {}
    fn prevent_idle_sleep(&self, _: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Err(anyhow!("the app decides this")))
    }
    fn app_path(&self) -> Result<PathBuf> {
        Ok(std::env::current_exe()?)
    }
    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        bail!("no {name}")
    }
    fn set_cursor_style(&self, _: CursorStyle) {}
    fn hide_cursor_until_mouse_moves(&self) {}
    fn is_cursor_visible(&self) -> bool {
        true
    }
    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }
    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        None
    }
    fn write_to_clipboard(&self, _: ClipboardItem) {}
    fn read_from_find_pasteboard(&self) -> Option<ClipboardItem> {
        None
    }
    fn write_to_find_pasteboard(&self, _: ClipboardItem) {}
    fn write_credentials(&self, _: &str, _: &str, _: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow!("the app keeps no secrets here")))
    }
    fn read_credentials(&self, _: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Ok(None))
    }
    fn delete_credentials(&self, _: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }
    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(NoKeyboard)
    }
    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }
    fn on_keyboard_layout_change(&self, _: Box<dyn FnMut()>) {}
}

struct NoKeyboard;

impl PlatformKeyboardLayout for NoKeyboard {
    fn id(&self) -> &str {
        ""
    }
    fn name(&self) -> &str {
        ""
    }
}

struct Guest(Rc<Surface>);

impl raw::HasWindowHandle for Guest {
    fn window_handle(&self) -> Result<raw::WindowHandle<'_>, raw::HandleError> {
        Err(raw::HandleError::NotSupported)
    }
}

impl raw::HasDisplayHandle for Guest {
    fn display_handle(&self) -> Result<raw::DisplayHandle<'_>, raw::HandleError> {
        Err(raw::HandleError::NotSupported)
    }
}

impl PlatformWindow for Guest {
    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), self.0.size.get())
    }
    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }
    fn content_size(&self) -> Size<Pixels> {
        self.0.size.get()
    }
    fn scale_factor(&self) -> f32 {
        self.0.scale.get()
    }
    /// The view brings its own colors.
    fn appearance(&self) -> WindowAppearance {
        WindowAppearance::Light
    }
    fn draw(&self, scene: &Scene) {
        self.0.show(scene);
    }
    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.0.stamps.clone()
    }
    fn schedule_frame(&self) {
        self.0.wake();
    }
    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        let surface = Rc::downgrade(&self.0);
        Some(Rc::new(move || {
            if let Some(surface) = surface.upgrade() {
                surface.wake();
            }
        }))
    }
    fn on_request_frame(&self, callback: Frame) {
        self.0.on_frame.replace(Some(callback));
    }
    fn on_resize(&self, callback: Resize) {
        self.0.on_resize.replace(Some(callback));
    }
    fn on_appearance_changed(&self, _: Box<dyn FnMut()>) {}
    /// GPUI paints less often in a window that is not in use.
    fn is_active(&self) -> bool {
        true
    }
    fn visibility(&self) -> WindowVisibility {
        WindowVisibility::Visible
    }
    fn is_maximized(&self) -> bool {
        false
    }
    fn resize(&mut self, _: Size<Pixels>) {}
    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }
    fn mouse_position(&self) -> Point<Pixels> {
        point(px(-1.0), px(-1.0))
    }
    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }
    fn capslock(&self) -> Capslock {
        Capslock::default()
    }
    fn set_input_handler(&mut self, _: PlatformInputHandler) {}
    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        None
    }
    fn prompt(
        &self,
        _: PromptLevel,
        _: &str,
        _: Option<&str>,
        _: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        None
    }
    fn activate(&self) {}
    fn is_hovered(&self) -> bool {
        false
    }
    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Transparent
    }
    fn set_title(&mut self, _: &str) {}
    fn set_background_appearance(&self, _: WindowBackgroundAppearance) {}
    fn minimize(&self) {}
    fn zoom(&self) {}
    fn toggle_fullscreen(&self) {}
    fn is_fullscreen(&self) -> bool {
        false
    }
    fn on_input(&self, _: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {}
    fn on_active_status_change(&self, _: Box<dyn FnMut(bool)>) {}
    fn on_visibility_change(&self, _: Box<dyn FnMut(WindowVisibility)>) {}
    fn on_hover_status_change(&self, _: Box<dyn FnMut(bool)>) {}
    fn on_moved(&self, _: Box<dyn FnMut()>) {}
    fn on_display_changed(&self, _: Box<dyn FnMut()>) {}
    fn on_should_close(&self, _: Box<dyn FnMut() -> bool>) {}
    fn on_hit_test_window_control(&self, _: Box<dyn FnMut() -> Option<WindowControlArea>>) {}
    fn on_close(&self, _: Box<dyn FnOnce()>) {}
    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }
    fn gpu_specs(&self) -> Option<GpuSpecs> {
        None
    }
    fn update_ime_position(&self, _: Bounds<Pixels>) {}
}
