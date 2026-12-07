use crate::{
    ble,
    config::{ColorTheme, Device, OscFormat, Settings},
    i18n::{Language, Text},
    osc,
    pulse::Source,
    service::{Action, Controller, Link, Snapshot},
};
use egui::{
    self, Align, Button, Color32, Context, FontFamily, FontId, Frame, Id, Layout, Margin, Rect,
    Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use std::{
    borrow::Cow,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

mod brand;
mod custom_osc;
mod fonts;
mod pulse_card;
mod software;
mod theme;
#[cfg(windows)]
mod title_bar;
use pulse_card::EcgAnimation;
use theme::Palette;

const CONTENT_WIDTH: f32 = 416.0;
const MAX_TEXTURE_SIDE: usize = 2048;
const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");
const REPOSITORY_LABEL: &str = "GitHub";
const OSC_FORMAT_CHOICES: [OscFormat; 3] =
    [OscFormat::Vrcosc, OscFormat::HrOsc, OscFormat::Custom];

enum UserEvent {
    Repaint(Duration),
    AccessKit(egui_winit::accesskit_winit::Event),
}

impl From<egui_winit::accesskit_winit::Event> for UserEvent {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        Self::AccessKit(event)
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let system_language = Language::system();
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut runner = Runner::new(system_language, proxy);
    event_loop.run_app(&mut runner)?;
    if let Some(error) = runner.startup_error {
        return Err(error);
    }
    Ok(())
}

struct Runner {
    system_language: Language,
    proxy: EventLoopProxy<UserEvent>,
    ctx: Context,
    window: Option<Window>,
    egui_state: Option<egui_winit::State>,
    viewport_info: egui::ViewportInfo,
    app: Option<App>,
    renderer: software::SoftwareRenderer,
    #[cfg(windows)]
    surface: software::GdiSurface,
    next_repaint: Option<Instant>,
    startup_error: Option<Box<dyn std::error::Error>>,
}

impl Runner {
    fn new(system_language: Language, proxy: EventLoopProxy<UserEvent>) -> Self {
        let ctx = Context::default();
        let repaint_proxy = proxy.clone();
        ctx.set_request_repaint_callback(move |info| {
            let _ = repaint_proxy.send_event(UserEvent::Repaint(info.delay));
        });
        Self {
            system_language,
            proxy,
            ctx,
            window: None,
            egui_state: None,
            viewport_info: egui::ViewportInfo::default(),
            app: None,
            renderer: software::SoftwareRenderer::default(),
            #[cfg(windows)]
            surface: software::GdiSurface::new(),
            next_repaint: None,
            startup_error: None,
        }
    }

    fn schedule_repaint(&mut self, delay: Duration) {
        schedule_repaint(&mut self.next_repaint, delay);
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(window), Some(egui_state), Some(app)) = (
            self.window.as_ref(),
            self.egui_state.as_mut(),
            self.app.as_mut(),
        ) else {
            return;
        };
        let size = window.inner_size();
        if window.is_minimized() == Some(true) || size.width == 0 || size.height == 0 {
            self.next_repaint = None;
            return;
        }

        self.next_repaint = None;
        egui_winit::update_viewport_info(&mut self.viewport_info, &self.ctx, window, false);
        let mut raw_input = egui_state.take_egui_input(window);
        #[cfg(windows)]
        {
            // Keep the dashboard and modal backdrops below the window controls.
            raw_input.safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 {
                top: title_bar::HEIGHT,
                ..Default::default()
            }));
        }
        raw_input.max_texture_side = Some(MAX_TEXTURE_SIDE);

        let mut clear = Color32::BLACK;
        let full_output = self.ctx.run(raw_input, |ctx| {
            clear = app.update(ctx, window);
        });
        let mut platform_output = full_output.platform_output;
        platform_output.commands.retain(|command| {
            if let egui::OutputCommand::OpenUrl(open_url) = command {
                open_external_url(window, &open_url.url);
                false
            } else {
                true
            }
        });
        egui_state.handle_platform_output(window, platform_output);

        let mut should_close = false;
        let mut actions = Vec::new();
        if let Some(viewport) = full_output.viewport_output.get(&egui::ViewportId::ROOT) {
            for command in &viewport.commands {
                if matches!(command, egui::ViewportCommand::Close) {
                    should_close = true;
                }
            }
            egui_winit::process_viewport_commands(
                &self.ctx,
                &mut self.viewport_info,
                viewport.commands.clone(),
                window,
                &mut actions,
            );
            schedule_repaint(&mut self.next_repaint, viewport.repaint_delay);
        }
        for action in actions {
            match action {
                egui_winit::ActionRequested::Cut => {
                    egui_state.egui_input_mut().events.push(egui::Event::Cut);
                    schedule_repaint(&mut self.next_repaint, Duration::ZERO);
                }
                egui_winit::ActionRequested::Copy => {
                    egui_state.egui_input_mut().events.push(egui::Event::Copy);
                    schedule_repaint(&mut self.next_repaint, Duration::ZERO);
                }
                egui_winit::ActionRequested::Paste => {
                    if let Some(text) = egui_state.clipboard_text() {
                        egui_state
                            .egui_input_mut()
                            .events
                            .push(egui::Event::Paste(text));
                        schedule_repaint(&mut self.next_repaint, Duration::ZERO);
                    }
                }
                egui_winit::ActionRequested::Screenshot(_) => {}
            }
        }
        if should_close {
            event_loop.exit();
            return;
        }

        self.renderer
            .apply_textures_delta(full_output.textures_delta);
        let primitives = self
            .ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);
        #[cfg(windows)]
        if let Some(hwnd) = win32_hwnd(window) {
            if self
                .surface
                .ensure_size(hwnd, size.width, size.height)
                .is_ok()
            {
                self.renderer.render_to_bgra(
                    self.surface.pixels_mut(),
                    size.width as usize,
                    size.height as usize,
                    full_output.pixels_per_point,
                    clear,
                    &primitives,
                );
                self.surface.present(hwnd);
            }
        }
        #[cfg(not(windows))]
        let _ = (clear, primitives);
    }
}

impl ApplicationHandler<UserEvent> for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let init = (|| -> Result<(), Box<dyn std::error::Error>> {
            let viewport = egui::ViewportBuilder::default()
                .with_title(self.system_language.text(Text::AppTitle))
                .with_inner_size([448.0, 872.0])
                .with_resizable(false)
                .with_maximize_button(false)
                .with_icon(brand::window_icon())
                .with_visible(false);
            #[cfg(windows)]
            let viewport = viewport
                .with_decorations(false)
                .with_inner_size([448.0, 872.0 + title_bar::HEIGHT]);

            let window = egui_winit::create_window(&self.ctx, event_loop, &viewport)?;
            let mut egui_state = egui_winit::State::new(
                self.ctx.clone(),
                egui::ViewportId::ROOT,
                event_loop,
                Some(window.scale_factor() as f32),
                window.theme(),
                Some(MAX_TEXTURE_SIDE),
            );
            egui_state.init_accesskit(event_loop, &window, self.proxy.clone());
            #[cfg(windows)]
            title_bar::round_corners(&window);
            egui_winit::update_viewport_info(&mut self.viewport_info, &self.ctx, &window, true);

            let wakeup_proxy = self.proxy.clone();
            let controller = Controller::start_with_wakeup(Arc::new(move || {
                let _ = wakeup_proxy.send_event(UserEvent::Repaint(Duration::ZERO));
            }))?;
            let preference = controller.snapshot().settings.language;
            // egui applies font definitions at the start of a pass.
            let font_language = configure(&self.ctx, preference, self.system_language);
            let app = App {
                controller,
                system_language: self.system_language,
                font_language,
                panel: Panel::Dashboard,
                ecg: EcgAnimation::default(),
                animate_ecg: system_animates(),
                appearance: None,
            };

            self.window = Some(window);
            self.egui_state = Some(egui_state);
            self.app = Some(app);
            Ok(())
        })();

        if let Err(error) = init {
            self.startup_error = Some(error);
            event_loop.exit();
            return;
        }

        self.render_frame(event_loop);
        if let Some(window) = &self.window {
            window.set_visible(true);
            window.request_redraw();
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Repaint(delay) => self.schedule_repaint(delay),
            UserEvent::AccessKit(event) => {
                let Some(egui_state) = self.egui_state.as_mut() else {
                    return;
                };
                match event.window_event {
                    egui_winit::accesskit_winit::WindowEvent::InitialTreeRequested => {
                        self.ctx.enable_accesskit();
                        self.schedule_repaint(Duration::ZERO);
                    }
                    egui_winit::accesskit_winit::WindowEvent::ActionRequested(request) => {
                        egui_state.on_accesskit_action_request(request);
                        self.schedule_repaint(Duration::ZERO);
                    }
                    egui_winit::accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                        self.ctx.disable_accesskit();
                    }
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        if window.id() != window_id {
            return;
        }
        match &event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                self.render_frame(event_loop);
                return;
            }
            _ => {}
        }
        if let Some(egui_state) = self.egui_state.as_mut() {
            let response = egui_state.on_window_event(window, &event);
            if response.repaint {
                self.schedule_repaint(Duration::ZERO);
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let size = window.inner_size();
        if window.is_minimized() == Some(true) || size.width == 0 || size.height == 0 {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        if let Some(when) = self.next_repaint {
            let now = Instant::now();
            if when <= now {
                self.next_repaint = None;
                window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(when));
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

#[cfg(windows)]
fn win32_hwnd(
    window: &impl raw_window_handle::HasWindowHandle,
) -> Option<windows::Win32::Foundation::HWND> {
    let raw_window_handle::RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw()
    else {
        return None;
    };
    Some(windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut _))
}

fn schedule_repaint(next_repaint: &mut Option<Instant>, delay: Duration) {
    if delay == Duration::MAX {
        return;
    }
    let now = Instant::now();
    let target = if delay.is_zero() {
        now
    } else {
        let Some(target) = now.checked_add(delay) else {
            return;
        };
        target
    };
    *next_repaint = Some(match *next_repaint {
        Some(existing) => existing.min(target),
        None => target,
    });
}

struct ExternalLinkDialog {
    url: &'static str,
    copied: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExternalLinkAction {
    None,
    Close,
    Open,
}

struct ExternalLinkResult {
    action: ExternalLinkAction,
    #[cfg(test)]
    open_rect: Rect,
    #[cfg(test)]
    cancel_rect: Rect,
    #[cfg(test)]
    copy_rect: Rect,
}

enum Panel {
    Dashboard,
    Devices {
        show_other: bool,
    },
    Settings {
        draft: Settings,
        destination: String,
        invalid: bool,
        confirm_reset: bool,
        #[cfg(windows)]
        vrcx: VrcxDraft,
        custom_editor: Option<custom_osc::Editor>,
        external_link: Option<ExternalLinkDialog>,
    },
}

#[cfg(windows)]
struct VrcxDraft {
    folder: Option<std::path::PathBuf>,
    enabled: bool,
    saved: bool,
    unavailable: Option<Text>,
    failed: bool,
}

#[cfg(windows)]
impl VrcxDraft {
    fn load() -> Self {
        let status = crate::vrcx::startup_folder().and_then(|folder| {
            folder
                .map(|folder| crate::vrcx::is_registered(&folder).map(|saved| (folder, saved)))
                .transpose()
        });
        let (folder, saved, unavailable) = match status {
            Ok(Some((folder, saved))) => (Some(folder), saved, None),
            Ok(None) => (None, false, Some(Text::VrcxAutoLaunchUnavailable)),
            Err(_) => (None, false, Some(Text::VrcxAutoLaunchError)),
        };
        Self {
            folder,
            enabled: saved,
            saved,
            unavailable,
            failed: false,
        }
    }

    fn apply(&mut self, enabled: bool) -> bool {
        self.failed = self.saved != enabled
            && self
                .folder
                .as_deref()
                .is_some_and(|folder| crate::vrcx::set_registered(folder, enabled).is_err());
        !self.failed
    }

    fn show(&mut self, ui: &mut Ui, language: Language, palette: &Palette) {
        if ui
            .add_enabled(
                self.unavailable.is_none(),
                egui::Checkbox::new(&mut self.enabled, language.text(Text::VrcxAutoLaunch)),
            )
            .changed()
        {
            self.failed = false;
        }
        if let Some(message) = self.unavailable {
            ui.label(language.text(message));
        } else {
            ui.label(language.text(Text::VrcxAutoLaunchHint));
        }
        self.show_failure(ui, language, palette);
    }

    fn show_failure(&self, ui: &mut Ui, language: Language, palette: &Palette) {
        if self.failed {
            ui.label(RichText::new(language.text(Text::VrcxAutoLaunchError)).color(palette.warning));
        }
    }
}

struct App {
    controller: Controller,
    system_language: Language,
    font_language: Language,
    panel: Panel,
    ecg: EcgAnimation,
    animate_ecg: bool,
    appearance: Option<ColorTheme>,
}

impl App {
    fn update(&mut self, ctx: &Context, window: &Window) -> Color32 {
        #[cfg(not(windows))]
        let _ = window;
        let snapshot = self.controller.snapshot();
        let preference = match &self.panel {
            Panel::Settings { draft, .. } => draft.language,
            _ => snapshot.settings.language,
        };
        let language = preference.resolve(self.system_language);
        if self.font_language != language {
            fonts::configure(ctx, language, self.system_language);
            self.font_language = language;
            ctx.request_discard("Apply the selected language fonts");
        }
        let appearance = theme::resolve(snapshot.settings.color_theme, ctx.system_theme());
        let palette = theme::palette(appearance);
        if self.appearance != Some(appearance) {
            ctx.set_theme(palette.mode);
            ctx.set_visuals(palette.visuals());
            self.appearance = Some(appearance);
        }
        let now = Instant::now();
        let bpm = snapshot
            .reading
            .filter(|_| self.animate_ecg)
            .map(|reading| reading.bpm);
        let phase = self.ecg.update(now, bpm);
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(palette.background)
                    .inner_margin(Margin::symmetric(16, 16)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width().min(CONTENT_WIDTH), 0.0),
                        Layout::top_down(Align::Min),
                        |ui| self.header(ui, &snapshot, palette, language),
                    );
                });
                ui.add_space(12.0);
                ui.spacing_mut().scroll = egui::style::ScrollStyle::floating();
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width().min(CONTENT_WIDTH), 0.0),
                                Layout::top_down(Align::Min),
                                |ui| self.dashboard(ui, &snapshot, now, phase, palette, language),
                            );
                        });
                    });
            });
        self.dialog(ctx, &snapshot, palette, language);
        #[cfg(windows)]
        title_bar::show(ctx, window, palette, language);
        if phase.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if !snapshot.points.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        palette.background
    }

    fn header(&mut self, ui: &mut Ui, state: &Snapshot, palette: &Palette, language: Language) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            brand::draw_logo(ui.painter(), rect, palette);
            ui.label(heading(language.text(Text::AppTitle), 22.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if settings_button(ui, palette, language).clicked() {
                    self.panel = Panel::Settings {
                        draft: state.settings.clone(),
                        destination: state.settings.osc_target.to_string(),
                        invalid: false,
                        confirm_reset: false,
                        #[cfg(windows)]
                        vrcx: VrcxDraft::load(),
                        custom_editor: None,
                        external_link: None,
                    };
                }
            });
        });
    }

    fn dashboard(
        &mut self,
        ui: &mut Ui,
        state: &Snapshot,
        now: Instant,
        phase: Option<f32>,
        palette: &Palette,
        language: Language,
    ) {
        pulse_card::show(ui, state, now, phase, palette, language);
        ui.add_space(6.0);
        self.device_card(ui, state, palette, language);
        ui.add_space(6.0);
        self.osc_card(ui, state, palette, language);
        if state.config_error.is_some() {
            ui.add_space(5.0);
            ui.label(RichText::new(language.text(Text::ConfigError)).color(palette.warning))
                .on_hover_text(state.config_error.as_deref().unwrap_or_default());
        }
    }

    fn device_card(
        &mut self,
        ui: &mut Ui,
        state: &Snapshot,
        palette: &Palette,
        language: Language,
    ) {
        card(ui, palette, |ui| {
            let (status, color, error) = match &state.link {
                Link::Idle if state.scanning => {
                    (language.text(Text::Scanning), palette.muted, None)
                }
                Link::Idle => (language.text(Text::Disconnected), palette.muted, None),
                Link::Connecting => (language.text(Text::Connecting), palette.warning, None),
                Link::Linked => (language.text(Text::Connected), palette.success, None),
                Link::Retry(error) => (
                    language.text(Text::Reconnecting),
                    palette.warning,
                    Some(ble_error_message(error, language)),
                ),
                Link::Disconnected(error) => (
                    language.text(Text::Disconnected),
                    palette.warning,
                    Some(ble_error_message(error, language)),
                ),
            };
            card_header(
                ui,
                Icon::Bluetooth,
                "Bluetooth LE",
                (status, color, error.as_deref()),
                palette,
            );

            let device = if matches!(state.link, Link::Retry(_)) {
                state.settings.device.as_ref()
            } else {
                state.device.as_ref().or(state.settings.device.as_ref())
            };
            let name =
                device.map_or_else(|| "—".into(), |device| device_name(device, true, language));
            let width = ui.available_width();
            ui.add_space(4.0);
            ui.label(detail(language.text(Text::Monitor)));
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(width - 86.0, 23.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(egui::Label::new(heading(&*name, 20.0)).truncate())
                            .on_hover_text(&*name);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    battery(ui, state, palette, language)
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let (button_width, tone) = if device.is_some() {
                    (
                        (width - ui.spacing().item_spacing.x) * 0.5,
                        ActionTone::Neutral,
                    )
                } else {
                    (width, ActionTone::Device)
                };
                let (label, stop_session) = connection_button(state);
                if dashboard_button(ui, button_width, language.text(label), tone, palette).clicked()
                {
                    if stop_session {
                        self.controller.send(Action::Disconnect);
                    } else if let Some(device) = device {
                        self.controller.send(Action::Connect(device.clone()));
                    } else {
                        self.open_devices(state);
                    }
                }
                if device.is_some()
                    && dashboard_button(
                        ui,
                        button_width,
                        language.text(Text::ChooseDevice),
                        ActionTone::Device,
                        palette,
                    )
                    .clicked()
                {
                    self.open_devices(state);
                }
            });
        });
    }

    fn osc_card(&self, ui: &mut Ui, state: &Snapshot, palette: &Palette, language: Language) {
        card(ui, palette, |ui| {
            let (status, color, error) = match &state.osc {
                osc::Status::Waiting => (language.text(Text::WaitingToSend), palette.muted, None),
                osc::Status::Paused => (language.text(Text::SendingPaused), palette.muted, None),
                osc::Status::Sending => (language.text(Text::Sending), palette.success, None),
                osc::Status::Error(error) => (
                    language.text(Text::SendError),
                    palette.warning,
                    Some(osc_error_message(error, language)),
                ),
            };
            card_header(
                ui,
                Icon::Osc,
                "VRChat OSC",
                (status, color, error.as_deref()),
                palette,
            );
            ui.add_space(4.0);
            ui.label(detail(language.text(Text::Destination)));
            let address = state.settings.osc_target.to_string();
            ui.add(egui::Label::new(RichText::new(&address).monospace().size(17.0)).wrap())
                .on_hover_text(address);
            ui.add_space(4.0);
            let label = if state.settings.osc_enabled {
                language.text(Text::StopSending)
            } else {
                language.text(Text::StartSending)
            };
            if dashboard_button(ui, ui.available_width(), label, ActionTone::Osc, palette).clicked()
            {
                let mut settings = state.settings.clone();
                settings.osc_enabled = !settings.osc_enabled;
                self.controller.send(Action::Settings(settings));
            }
        });
    }

    fn open_devices(&mut self, state: &Snapshot) {
        if !state.scanning {
            self.controller.send(Action::Scan);
        }
        self.panel = Panel::Devices { show_other: false };
    }

    fn dialog(&mut self, ctx: &Context, state: &Snapshot, palette: &Palette, language: Language) {
        let max_width = (ctx.content_rect().width() - 64.0).min(400.0);
        let max_height = (ctx.content_rect().height() - 108.0).max(220.0);
        let mut close = false;
        match &mut self.panel {
            Panel::Dashboard => {}
            Panel::Devices { show_other } => {
                let modal = egui::Modal::new(Id::new("devices"))
                    .frame(dialog_frame(palette))
                    .show(ctx, |ui| {
                        ui.set_width(max_width);
                        ui.label(heading(language.text(Text::ChooseMonitor), 23.0));
                        ui.add_space(8.0);
                        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                        ScrollArea::vertical()
                            .max_height((max_height - 110.0).max(100.0))
                            .show(ui, |ui| {
                                let mut listed = false;
                                let mut has_other_devices = false;
                                for (device, is_heart_monitor) in device_choices(state) {
                                    has_other_devices |= !is_heart_monitor;
                                    if !is_heart_monitor && !*show_other {
                                        continue;
                                    }
                                    listed = true;
                                    ui.push_id(device.address, |ui| {
                                        device_row(
                                            ui,
                                            (device, is_heart_monitor),
                                            state,
                                            &self.controller,
                                            &mut close,
                                            palette,
                                            language,
                                        )
                                    });
                                }
                                if !listed {
                                    if state.scanning {
                                        ui.horizontal(|ui| {
                                            ui.spinner();
                                            ui.label(detail(language.text(Text::ScanningMonitors)));
                                        });
                                    } else if let Some(error) = &state.scan_error {
                                        ui.label(
                                            RichText::new(language.text(Text::CheckBluetooth))
                                                .color(palette.warning),
                                        )
                                        .on_hover_text(ble_error_message(error, language).as_ref());
                                    } else {
                                        ui.label(detail(language.text(Text::ScanHint)));
                                    }
                                }
                                if has_other_devices {
                                    ui.add_space(5.0);
                                    ui.checkbox(show_other, language.text(Text::OtherPaired));
                                }
                            });
                        ui.add_space(13.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled_ui(!state.scanning, |ui| {
                                    button(ui, language.text(Text::ScanAgain), false, palette)
                                })
                                .inner
                                .clicked()
                            {
                                self.controller.send(Action::Scan);
                            }
                            if state.settings.device.is_some()
                                && ui
                                    .add_enabled_ui(state.settings.auto_connect, |ui| {
                                        button(
                                            ui,
                                            language.text(Text::DisableAutoConnect),
                                            false,
                                            palette,
                                        )
                                    })
                                    .inner
                                    .clicked()
                            {
                                let mut settings = state.settings.clone();
                                settings.auto_connect = false;
                                self.controller.send(Action::Settings(settings));
                            }
                            close |=
                                button(ui, language.text(Text::Close), false, palette).clicked();
                        });
                    });
                close |= modal.should_close();
            }
            Panel::Settings {
                draft,
                destination,
                custom_editor,
                ..
            } if custom_editor.is_some() => {
                let target = parse_osc_target(destination);
                match custom_editor.as_mut().unwrap().show(
                    ctx,
                    palette,
                    language,
                    max_width,
                    max_height,
                    target,
                    state.settings.osc_enabled,
                    |target, rules, frame| self.controller.test_osc(target, rules, frame),
                ) {
                    custom_osc::ResultAction::Apply(rules) => {
                        draft.osc_custom = rules;
                        *custom_editor = None;
                    }
                    custom_osc::ResultAction::Cancel => *custom_editor = None,
                    custom_osc::ResultAction::Continue => {}
                }
            }
            Panel::Settings {
                confirm_reset,
                #[cfg(windows)]
                vrcx,
                ..
            } if *confirm_reset => {
                let modal = egui::Modal::new(Id::new("reset-settings"))
                    .frame(dialog_frame(palette))
                    .show(ctx, |ui| {
                        ui.set_width(max_width);
                        ui.label(heading(language.text(Text::ResetTitle), 20.0));
                        ui.label(language.text(Text::ResetDetails));
                        #[cfg(windows)]
                        if vrcx.saved {
                            ui.label(language.text(Text::VrcxAutoLaunchReset));
                            vrcx.show_failure(ui, language, palette);
                        }
                        ui.add_space(9.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if button(ui, language.text(Text::Reset), true, palette).clicked() {
                                #[cfg(windows)]
                                if !vrcx.apply(false) {
                                    return;
                                }
                                self.controller.send(Action::ResetSettings);
                                close = true;
                            }
                            if button(ui, language.text(Text::Cancel), false, palette).clicked() {
                                *confirm_reset = false;
                            }
                        });
                    });
                if modal.should_close() {
                    *confirm_reset = false;
                }
            }
            Panel::Settings { external_link, .. } if external_link.is_some() => {
                let dialog = external_link.as_mut().unwrap();
                if show_external_link_dialog(ctx, dialog, max_width, palette, language).action
                    != ExternalLinkAction::None
                {
                    *external_link = None;
                }
            }
            Panel::Settings {
                draft,
                destination,
                invalid,
                confirm_reset,
                #[cfg(windows)]
                vrcx,
                custom_editor,
                external_link,
            } => {
                let compact = max_width < 360.0;
                let (footer_layout, footer_height) = if compact {
                    (Layout::top_down(Align::Min), 104.0)
                } else {
                    (Layout::left_to_right(Align::Center), 64.0)
                };
                let modal = egui::Modal::new(Id::new("settings"))
                    .frame(dialog_frame(palette))
                    .show(ctx, |ui| {
                        ui.set_width(max_width);
                        ui.label(heading(language.text(Text::Settings), 23.0));
                        ui.add_space(8.0);
                        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                        ScrollArea::vertical()
                            .max_height(max_height - footer_height)
                            .show(ui, |ui| {
                                language_picker(ui, &mut draft.language, language);
                                ui.add_space(7.0);
                                ui.separator();
                                ui.add_space(7.0);
                                theme_picker(ui, &mut draft.color_theme, language);
                                ui.add_space(7.0);
                                ui.separator();
                                ui.add_space(7.0);
                                #[cfg(windows)]
                                {
                                    vrcx.show(ui, language, palette);
                                    ui.add_space(7.0);
                                    ui.separator();
                                    ui.add_space(7.0);
                                }
                                ui.label(heading("Bluetooth LE", 15.0));
                                ui.checkbox(
                                    &mut draft.auto_connect,
                                    language.text(Text::AutoConnect),
                                );
                                ui.add_space(7.0);
                                ui.separator();
                                ui.add_space(7.0);
                                ui.label(heading(language.text(Text::Fallback), 15.0));
                                ui.checkbox(
                                    &mut draft.simulate,
                                    language.text(Text::EstimateFromHistory),
                                );
                                ui.add_enabled_ui(draft.simulate, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let label = ui.label(language.text(Text::History));
                                        ui.add(
                                            egui::Slider::new(&mut draft.history_minutes, 1..=10)
                                                .suffix(language.text(Text::MinuteSuffix)),
                                        )
                                        .labelled_by(label.id);
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        let label = ui.label(language.text(Text::EstimateDuration));
                                        egui::ComboBox::from_id_salt("fallback-duration")
                                            .selected_text(duration_label(
                                                draft.timeout_minutes,
                                                language,
                                            ))
                                            .show_ui(ui, |ui| {
                                                for minutes in [0, 1, 5, 15, 30, 60] {
                                                    ui.selectable_value(
                                                        &mut draft.timeout_minutes,
                                                        minutes,
                                                        duration_label(minutes, language),
                                                    );
                                                }
                                            })
                                            .response
                                            .labelled_by(label.id);
                                    });
                                });
                                ui.add_space(7.0);
                                ui.separator();
                                ui.add_space(7.0);
                                ui.label(heading("VRChat OSC", 15.0));
                                ui.checkbox(&mut draft.osc_enabled, language.text(Text::EnableOsc));
                                ui.horizontal_wrapped(|ui| {
                                    let label = ui.label(language.text(Text::OscFormat));
                                    egui::ComboBox::from_id_salt("osc-format")
                                        .selected_text(osc_format_label(draft.osc_format, language))
                                        .show_ui(ui, |ui| {
                                            for format in OSC_FORMAT_CHOICES {
                                                ui.selectable_value(
                                                    &mut draft.osc_format,
                                                    format,
                                                    osc_format_label(format, language),
                                                );
                                            }
                                        })
                                        .response
                                        .labelled_by(label.id);
                                    if draft.osc_format == OscFormat::Custom
                                        && button(
                                            ui,
                                            language.text(Text::Configure),
                                            false,
                                            palette,
                                        )
                                        .clicked()
                                    {
                                        *custom_editor =
                                            Some(custom_osc::Editor::new(draft.osc_custom.clone()));
                                    }
                                });
                                if draft.osc_format == OscFormat::Custom
                                    && let Err(error) = osc::custom::validate(&draft.osc_custom)
                                {
                                    ui.label(
                                        RichText::new(validation_message(error, language).as_ref())
                                            .color(palette.warning),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    let label = ui.label(language.text(Text::Destination));
                                    let response = ui
                                        .add(
                                            egui::TextEdit::singleline(destination)
                                                .desired_width(ui.available_width())
                                                .font(egui::TextStyle::Monospace),
                                        )
                                        .labelled_by(label.id);
                                    if response.changed() {
                                        *invalid = false;
                                    }
                                });
                                if *invalid {
                                    ui.label(
                                        RichText::new(language.text(Text::InvalidTarget))
                                            .color(palette.warning),
                                    );
                                }
                                ui.add_space(7.0);
                                ui.separator();
                                ui.add_space(7.0);
                                if settings_about(ui, language).clicked() {
                                    *external_link = Some(ExternalLinkDialog {
                                        url: REPOSITORY_URL,
                                        copied: false,
                                    });
                                }
                            });
                        ui.add_space(9.0);
                        ui.with_layout(footer_layout, |ui| {
                            if button(ui, language.text(Text::ResetDefaults), false, palette)
                                .clicked()
                            {
                                #[cfg(windows)]
                                {
                                    vrcx.failed = false;
                                }
                                *confirm_reset = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let valid = draft.osc_format != OscFormat::Custom
                                    || osc::custom::validate(&draft.osc_custom).is_ok();
                                if ui
                                    .add_enabled_ui(valid, |ui| {
                                        button(ui, language.text(Text::Save), true, palette)
                                    })
                                    .inner
                                    .clicked()
                                {
                                    if let Some(target) = parse_osc_target(destination) {
                                        #[cfg(windows)]
                                        if !vrcx.apply(vrcx.enabled) {
                                            return;
                                        }
                                        draft.osc_target = target;
                                        self.controller.send(Action::Settings(draft.clone()));
                                        close = true;
                                    } else {
                                        *invalid = true;
                                    }
                                }
                                close |= button(ui, language.text(Text::Cancel), false, palette)
                                    .clicked();
                            });
                        });
                    });
                close |= modal.should_close();
            }
        }
        if close {
            self.panel = Panel::Dashboard;
        }
    }
}

fn app_version_line(language: Language) -> String {
    format!("{} - {APP_VERSION}", language.text(Text::AppTitle))
}

fn settings_about(ui: &mut Ui, language: Language) -> Response {
    ui.label(detail(app_version_line(language)));
    ui.add(egui::Link::new(RichText::new(REPOSITORY_LABEL).size(13.0)))
        .on_hover_text(REPOSITORY_URL)
}

fn show_external_link_dialog(
    ctx: &Context,
    dialog: &mut ExternalLinkDialog,
    max_width: f32,
    palette: &Palette,
    language: Language,
) -> ExternalLinkResult {
    let mut action = ExternalLinkAction::None;
    let mut open_rect = Rect::NOTHING;
    let mut cancel_rect = Rect::NOTHING;
    let mut copy_rect = Rect::NOTHING;
    let modal = egui::Modal::new(Id::new("external-link"))
        .frame(dialog_frame(palette))
        .show(ctx, |ui| {
            ui.set_width(max_width);
            ui.label(heading(language.text(Text::ExternalLinkTitle), 20.0));
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(dialog.url).monospace().size(13.0)).wrap());
            if dialog.copied {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(language.text(Text::Copied))
                        .size(13.0)
                        .color(palette.success),
                );
            }
            ui.add_space(9.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let open_button = button(ui, language.text(Text::Open), true, palette);
                open_rect = open_button.rect;
                if open_button.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(dialog.url));
                    action = ExternalLinkAction::Open;
                }
                let cancel_button = button(ui, language.text(Text::Cancel), false, palette);
                cancel_rect = cancel_button.rect;
                if cancel_button.clicked() {
                    action = ExternalLinkAction::Close;
                }
                let copy_button = button(ui, language.text(Text::Copy), false, palette);
                copy_rect = copy_button.rect;
                if copy_button.clicked() {
                    ctx.copy_text(dialog.url.to_owned());
                    dialog.copied = true;
                }
            });
        });
    if action == ExternalLinkAction::None && modal.should_close() {
        action = ExternalLinkAction::Close;
    }
    #[cfg(not(test))]
    let _ = (open_rect, cancel_rect, copy_rect);
    ExternalLinkResult {
        action,
        #[cfg(test)]
        open_rect,
        #[cfg(test)]
        cancel_rect,
        #[cfg(test)]
        copy_rect,
    }
}

fn is_allowed_external_url(url: &str) -> bool {
    url.starts_with("https://") && !url.contains('\0')
}

fn open_external_url(window: &Window, url: &str) {
    if !is_allowed_external_url(url) {
        return;
    }
    #[cfg(windows)]
    {
        use windows::{
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
            core::PCWSTR,
        };

        let operation: Vec<u16> = "open".encode_utf16().chain([0]).collect();
        let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
        unsafe {
            ShellExecuteW(
                win32_hwnd(window),
                PCWSTR(operation.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

fn parse_osc_target(value: &str) -> Option<SocketAddr> {
    value
        .trim()
        .parse::<SocketAddr>()
        .ok()
        .filter(|target| target.port() != 0)
}

fn ble_error_message(error: &ble::Error, language: Language) -> Cow<'_, str> {
    let text = match error {
        ble::Error::Native(error) => return error.as_str().into(),
        ble::Error::WindowsRequired => Text::WindowsRequired,
        ble::Error::Timeout => Text::BluetoothTimeout,
        ble::Error::RadioOff => Text::BluetoothOff,
        ble::Error::ServiceAccess(code) => {
            return language.format(Text::GattServiceAccess, code).into();
        }
        ble::Error::CharacteristicAccess(code) => {
            return language.format(Text::GattCharacteristicAccess, code).into();
        }
        ble::Error::ServiceMissing => Text::GattServiceMissing,
        ble::Error::CharacteristicMissing => Text::GattCharacteristicMissing,
        ble::Error::NotificationsUnsupported => Text::NotifyUnsupported,
        ble::Error::NotificationsFailed(code) => {
            return language.format(Text::NotifyFailed, code).into();
        }
        ble::Error::NotificationsEnded => Text::NotifyEnded,
        ble::Error::NotificationsInterrupted => Text::NotifyInterrupted,
        ble::Error::ConnectionLost => Text::MonitorLost,
    };
    language.text(text).into()
}

fn validation_message(
    error: osc::custom::ValidationError,
    language: Language,
) -> Cow<'static, str> {
    use osc::custom::ValidationError;
    let text = match error {
        ValidationError::NameRequired => Text::NameRequired,
        ValidationError::NameInvalid => Text::NameInvalid,
        ValidationError::InputTypeMismatch => Text::InputTypeMismatch,
        ValidationError::InvalidRange => Text::InvalidRange,
        ValidationError::InvalidFixedValue => Text::InvalidFixedValue,
        ValidationError::DuplicateAddress => Text::DuplicateAddress,
        ValidationError::NoParameters => Text::NoParameters,
        ValidationError::TooManyParameters => {
            return language
                .format(Text::TooManyParameters, osc::custom::MAX_RULES)
                .into();
        }
    };
    language.text(text).into()
}

fn osc_error_message(error: &osc::Error, language: Language) -> Cow<'_, str> {
    match error {
        osc::Error::Io(error) => error.as_str().into(),
        osc::Error::InvalidRules(error) => validation_message(*error, language),
        osc::Error::LiveOutputEnabled => language.text(Text::StopLiveOutput).into(),
    }
}

fn connection_button(state: &Snapshot) -> (Text, bool) {
    let estimating = state
        .reading
        .is_some_and(|reading| reading.source == Source::Estimated);
    match state.link {
        Link::Linked => (Text::Disconnect, true),
        _ if estimating => (Text::Stop, true),
        Link::Connecting => (Text::Disconnect, true),
        _ => (Text::Connect, false),
    }
}

fn device_choices(state: &Snapshot) -> impl Iterator<Item = (&Device, bool)> {
    let current = state.device.as_ref();
    let saved = state.settings.device.as_ref();
    let saved_only =
        saved.filter(|device| current.is_none_or(|active| active.address != device.address));
    current
        .into_iter()
        .chain(saved_only)
        .map(|device| (device, true))
        .chain(state.devices.iter().filter_map(move |candidate| {
            let device = &candidate.device;
            [current, saved]
                .into_iter()
                .flatten()
                .all(|known| known.address != device.address)
                .then_some((device, candidate.heart_monitor))
        }))
}

fn device_row(
    ui: &mut Ui,
    (device, is_heart_monitor): (&Device, bool),
    state: &Snapshot,
    controller: &Controller,
    close: &mut bool,
    palette: &Palette,
    language: Language,
) {
    let link = state
        .device
        .as_ref()
        .filter(|current| current.address == device.address)
        .map(|_| &state.link);
    let registered = state
        .settings
        .device
        .as_ref()
        .is_some_and(|saved| saved.address == device.address);
    let registration = if registered {
        language.text(Text::SavedDevice)
    } else if device.paired_id.is_some() {
        language.text(Text::PairedDevice)
    } else {
        "Bluetooth LE"
    };
    let detail_text = match link {
        Some(Link::Retry(_)) => format!("{registration} · {}", language.text(Text::Reconnecting)),
        Some(Link::Disconnected(_)) | None if registered => {
            format!("{registration} · {}", language.text(Text::Disconnected))
        }
        _ => registration.to_owned(),
    };
    let name = device_name(device, is_heart_monitor, language);
    Frame::new()
        .fill(palette.control)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            let available = ui.available_width();
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(available - 105.0, 28.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.add(egui::Label::new(heading(&*name, 15.0)).truncate())
                            .on_hover_text(&*name);
                        ui.add(egui::Label::new(detail(&detail_text)).truncate())
                            .on_hover_text(detail_text);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match link {
                    Some(Link::Linked) => {
                        tag(ui, language.text(Text::Connected), palette.success);
                    }
                    Some(Link::Connecting) => {
                        tag(ui, language.text(Text::Connecting), palette.warning);
                    }
                    _ => {
                        if button(ui, language.text(Text::Connect), true, palette).clicked() {
                            controller.send(Action::Connect(device.clone()));
                            *close = true;
                        }
                    }
                });
            });
        });
}

fn device_name(device: &Device, is_heart_monitor: bool, language: Language) -> Cow<'_, str> {
    let suffix = device.address & 0xffff;
    // Earlier versions saved the generated label as the name of unnamed advertisements.
    let legacy_name =
        device.paired_id.is_none() && device.name == format!("BLE 心拍計 {suffix:04X}");
    if device.name.is_empty() || legacy_name {
        let text = if is_heart_monitor {
            Text::UnnamedMonitor
        } else {
            Text::UnnamedDevice
        };
        language.format(text, format_args!("{suffix:04X}")).into()
    } else {
        device.name.as_str().into()
    }
}

fn language_picker(ui: &mut Ui, preference: &mut Language, language: Language) {
    let label = ui.label(heading(language.text(Text::Language), 15.0));
    egui::ComboBox::from_id_salt("language")
        .selected_text(fonts::language_label(*preference, language))
        .width(188.0)
        .show_ui(ui, |ui| {
            for choice in Language::CHOICES {
                ui.selectable_value(preference, choice, fonts::language_label(choice, language));
            }
        })
        .response
        .labelled_by(label.id);
}

fn theme_picker(ui: &mut Ui, preference: &mut ColorTheme, language: Language) {
    let label = ui.label(heading(language.text(Text::ColorTheme), 15.0));
    let system = ui.ctx().system_theme();
    let selected = language.text(theme::label(*preference));
    egui::ComboBox::from_id_salt("color-theme")
        .selected_text(selected)
        .width(188.0)
        .show_ui(ui, |ui| {
            for choice in theme::CHOICES {
                let sample = theme::palette(theme::resolve(choice, system));
                theme_choice(
                    ui,
                    preference,
                    choice,
                    language.text(theme::label(choice)),
                    &sample,
                );
            }
        })
        .response
        .labelled_by(label.id);
}

fn theme_choice(
    ui: &mut Ui,
    preference: &mut ColorTheme,
    choice: ColorTheme,
    label: &str,
    sample: &Palette,
) -> Response {
    let swatch = Id::new("theme-swatch");
    let width = ui.available_width();
    let row = Button::selectable(
        *preference == choice,
        (egui::Atom::custom(swatch, vec2(14.0, 14.0)), label),
    )
    .min_size(vec2(width, 0.0))
    .atom_ui(ui);
    if let Some(rect) = row.rect(swatch) {
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, sample.background);
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0_f32, sample.border),
            StrokeKind::Inside,
        );
        painter.circle_filled(rect.center(), 3.5, sample.accent);
    }
    let mut response = row.response;
    if response.clicked() && *preference != choice {
        *preference = choice;
        response.mark_changed();
    }
    response
}

fn osc_format_label(format: OscFormat, language: Language) -> &'static str {
    match format {
        OscFormat::Vrcosc => language.text(Text::OscFormatVrcosc),
        OscFormat::HrOsc => language.text(Text::OscFormatHrOsc),
        OscFormat::Custom => language.text(Text::Custom),
    }
}

fn duration_label(minutes: u64, language: Language) -> String {
    if minutes == 0 {
        language.text(Text::UntilReconnect).into()
    } else {
        format!("{minutes}{}", language.text(Text::MinuteSuffix))
    }
}

fn system_animates() -> bool {
    #[cfg(windows)]
    {
        use windows::{
            Win32::UI::WindowsAndMessaging::{
                SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                SystemParametersInfoW,
            },
            core::BOOL,
        };

        let mut enabled = BOOL(1);
        // SPI_GETCLIENTAREAANIMATION writes one BOOL through the output pointer.
        if unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut BOOL).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
        {
            return enabled.as_bool();
        }
    }
    true
}

fn battery(ui: &mut Ui, state: &Snapshot, palette: &Palette, language: Language) {
    let value = state.battery;
    let color = match value {
        Some(0..=20) => palette.warning,
        Some(_) => palette.success,
        None => palette.muted,
    };
    ui.spacing_mut().item_spacing.x = 6.0;
    let label = value.map_or("—".into(), |value| format!("{value}%"));
    let help = if value.is_some() {
        language.format(Text::BatteryLevel, &label)
    } else {
        language.text(Text::BatteryUnavailable).into()
    };
    ui.label(heading(label, 15.0)).on_hover_text(&help);
    let (rect, response) = ui.allocate_exact_size(vec2(25.0, 16.0), Sense::hover());
    let body = Rect::from_min_max(
        pos2(rect.left() + 1.0, rect.top() + 2.0),
        pos2(rect.right() - 5.0, rect.bottom() - 2.0),
    );
    ui.painter()
        .rect_stroke(body, 3.0, Stroke::new(1.2_f32, color), StrokeKind::Inside);
    ui.painter().rect_filled(
        Rect::from_min_size(
            pos2(body.right() + 1.0, body.center().y - 2.3),
            vec2(2.5, 4.6),
        ),
        1.0,
        color,
    );
    if let Some(value) = value {
        let inset = body.shrink(3.0);
        ui.painter().rect_filled(
            Rect::from_min_size(
                inset.min,
                vec2(
                    inset.width() * f32::from(value.min(100)) / 100.0,
                    inset.height(),
                ),
            ),
            1.0,
            color,
        );
    }
    response.on_hover_text(help);
}

fn card(ui: &mut Ui, palette: &Palette, contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(palette.surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(22.0)
        .inner_margin(Margin::symmetric(15, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui);
        });
}

fn card_header(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    (status, color, error): (&str, Color32, Option<&str>),
    palette: &Palette,
) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 33.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            icon_tile(ui, icon, palette);
            ui.label(heading(title, 16.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let badge = tag(ui, status, color);
                if let Some(error) = error {
                    badge.on_hover_text(error);
                }
            });
        },
    );
}

enum ActionTone {
    Neutral,
    Device,
    Osc,
}

fn dashboard_button(
    ui: &mut Ui,
    width: f32,
    label: &str,
    tone: ActionTone,
    palette: &Palette,
) -> Response {
    let (fill, border, ink) = match tone {
        ActionTone::Neutral => (palette.control, palette.button_border, palette.text),
        ActionTone::Device => (
            palette.bluetooth.button.0,
            palette.bluetooth.button.1,
            palette.bluetooth.ink,
        ),
        ActionTone::Osc => (palette.osc.button.0, palette.osc.button.1, palette.osc.ink),
    };
    ui.scope(|ui| {
        let visuals = &mut ui.visuals_mut().widgets;
        visuals.inactive.weak_bg_fill = fill;
        visuals.inactive.bg_stroke = Stroke::new(1.0_f32, border);
        visuals.hovered.weak_bg_fill = fill.lerp_to_gamma(ink, 0.09);
        visuals.hovered.bg_stroke = Stroke::new(1.0_f32, border.lerp_to_gamma(ink, 0.35));
        visuals.active.weak_bg_fill = fill.lerp_to_gamma(ink, 0.18);
        visuals.active.bg_stroke = Stroke::new(1.0_f32, ink);
        let response = ui
            .add_sized(
                vec2(width, 46.0),
                Button::new(heading(label, 14.0).color(ink)).corner_radius(12.0),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect,
                12.0,
                Stroke::new(2.0_f32, palette.accent),
                StrokeKind::Inside,
            );
        }
        response
    })
    .inner
}

fn dialog_frame(palette: &Palette) -> Frame {
    Frame::new()
        .fill(palette.surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(17.0)
        .inner_margin(Margin::same(20))
        .shadow(egui::epaint::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(120),
        })
}

fn heading(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, family("heading")))
}

fn detail(text: impl Into<String>) -> RichText {
    RichText::new(text).size(13.0).weak()
}

fn button(ui: &mut Ui, text: &str, primary: bool, palette: &Palette) -> Response {
    let mut button = Button::new(RichText::new(text).size(14.0).color(if primary {
        palette.on_accent
    } else {
        palette.text
    }))
    .min_size(vec2(62.0, 34.0))
    .corner_radius(8.0);
    if primary {
        button = button.fill(palette.accent);
    }
    let response = ui
        .add(button)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if primary && (response.hovered() || response.has_focus()) && ui.is_enabled() {
        ui.painter().rect_stroke(
            response.rect,
            8.0,
            Stroke::new(2.0_f32, palette.text),
            StrokeKind::Inside,
        );
    }
    response
}

fn settings_button(ui: &mut Ui, palette: &Palette, language: Language) -> Response {
    let response = ui
        .add(
            Button::new("")
                .min_size(vec2(46.0, 46.0))
                .corner_radius(15.0)
                .stroke(Stroke::new(1.0_f32, palette.border)),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(language.text(Text::Settings));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            language.text(Text::Settings),
        )
    });
    let center = response.rect.center();
    let tooth = [(-0.28, 6.5), (-0.18, 9.0), (0.18, 9.0), (0.28, 6.5)];
    let outline = (0..8)
        .flat_map(|index| {
            tooth.map(move |(offset, radius)| {
                let angle = (index as f32 + offset) * std::f32::consts::FRAC_PI_4;
                center + vec2(angle.cos(), angle.sin()) * radius
            })
        })
        .collect();
    let stroke = Stroke::new(1.55_f32, palette.text);
    ui.painter().add(Shape::closed_line(outline, stroke));
    ui.painter().circle_stroke(center, 2.6, stroke);
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            15.0,
            Stroke::new(2.0_f32, palette.accent),
            StrokeKind::Inside,
        );
    }
    response
}

fn tag(ui: &mut Ui, text: &str, color: Color32) -> Response {
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.28)))
        .corner_radius(14.0)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let dot = |ui: &mut Ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.0, color);
                };
                let label = RichText::new(text).size(12.0).color(color);
                if ui.layout().prefer_right_to_left() {
                    ui.label(label);
                    dot(ui);
                } else {
                    dot(ui);
                    ui.label(label);
                }
            });
        })
        .response
}

enum Icon {
    Bluetooth,
    Osc,
}

fn icon_tile(ui: &mut Ui, kind: Icon, palette: &Palette) {
    let (tile, _) = ui.allocate_exact_size(vec2(33.0, 33.0), Sense::hover());
    let tint = match kind {
        Icon::Bluetooth => palette.bluetooth,
        Icon::Osc => palette.osc,
    };
    let (fill, border) = tint.tile;
    let color = tint.ink;
    ui.painter().rect_filled(tile, 11.0, fill);
    ui.painter()
        .rect_stroke(tile, 11.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let rect = Rect::from_center_size(tile.center(), vec2(20.0, 20.0));
    let stroke = Stroke::new(1.55_f32, color);
    let path = |pairs: &[(f32, f32)]| {
        Shape::line(
            pairs.iter().map(|&(x, y)| rect.min + vec2(x, y)).collect(),
            stroke,
        )
    };
    match kind {
        Icon::Bluetooth => {
            ui.painter()
                .add(path(&[(10.0, 2.0), (15.0, 6.0), (5.5, 14.5)]));
            ui.painter()
                .add(path(&[(5.5, 5.5), (15.0, 14.0), (10.0, 18.0), (10.0, 2.0)]));
        }
        Icon::Osc => {
            let center = rect.center();
            ui.painter().circle_filled(center, 1.5, color);
            for side in [-1.0, 1.0] {
                for radius in [4.5, 8.5] {
                    let arc = (0..=10)
                        .map(|step| {
                            let angle = step as f32 * 0.15 - 0.75;
                            center + vec2(side * angle.cos(), angle.sin()) * radius
                        })
                        .collect();
                    ui.painter().add(Shape::line(arc, stroke));
                }
            }
        }
    }
}


fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

fn configure(ctx: &Context, preference: Language, system_language: Language) -> Language {
    let language = preference.resolve(system_language);
    fonts::configure(ctx, language, system_language);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.interact_size.y = 25.0;
        style.spacing.slider_width = 122.0;
        for entry in style
            .text_styles
            .values_mut()
            .filter(|font| font.size < 18.0)
        {
            entry.size = entry.size.max(14.0);
        }
    });
    language
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ble::Candidate;
    use crate::pulse::Reading;

    #[test]
    fn theme_choice_hovers_and_selects_in_the_blank_end_of_the_row() {
        let ctx = Context::default();
        let _ = configure(&ctx, Language::English, Language::English);
        let mut preference = ColorTheme::System;
        let sample = theme::palette(theme::resolve(ColorTheme::Blue, None));
        let mut frame = |events: Vec<egui::Event>| {
            let mut response = None;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(220.0, 100.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    response = Some(theme_choice(
                        ui,
                        &mut preference,
                        ColorTheme::Blue,
                        "Blue",
                        &sample,
                    ));
                });
            });
            response.unwrap()
        };
        let row = frame(vec![]);
        let pos = pos2(row.rect.right() - 12.0, row.rect.center().y);
        assert!(pos.x > row.rect.left() + 120.0);
        assert!(frame(vec![egui::Event::PointerMoved(pos)]).hovered());
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![button(true)]);
        let response = frame(vec![button(false)]);
        assert!(response.clicked());
        assert!(response.changed());
        assert_eq!(preference, ColorTheme::Blue);
    }

    #[test]
    fn app_version_and_repository_match_cargo_metadata() {
        assert_eq!(REPOSITORY_URL, "https://github.com/kurokuru/PluseKeep");
        let expected = format!("Plus Keep - v{}", env!("CARGO_PKG_VERSION"));
        assert_eq!(expected, "Plus Keep - v1.0.0");
        for language in Language::CHOICES {
            assert_eq!(app_version_line(language), expected, "{language:?}");
        }
    }

    #[test]
    fn settings_about_github_link_requests_confirmation_without_opening_url() {
        let ctx = Context::default();
        let _ = configure(&ctx, Language::Japanese, Language::Japanese);
        let frame = |events: Vec<egui::Event>| {
            let mut response = None;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 120.0))),
                events,
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    response = Some(settings_about(ui, Language::Japanese));
                });
            });
            (output, response.unwrap())
        };
        let (initial, link) = frame(vec![]);
        assert!(initial.platform_output.commands.is_empty());

        let pos = link.rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![button(true)]);
        let (clicked, response) = frame(vec![button(false)]);
        assert!(response.clicked());
        assert!(!clicked.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::OpenUrl(_))
        }));
    }

    #[test]
    fn external_link_dialog_handles_copy_cancel_and_open() {
        fn click_button(
            language: Language,
            target: impl Fn(&ExternalLinkResult) -> Rect,
            dialog: &mut ExternalLinkDialog,
        ) -> (ExternalLinkResult, egui::FullOutput) {
            let ctx = Context::default();
            let _ = configure(&ctx, language, language);
            let palette = theme::palette(ColorTheme::Black);
            let run_frame = |dialog: &mut ExternalLinkDialog, events: Vec<egui::Event>| {
                let mut result = None;
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(448.0, 320.0))),
                    events,
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    result = Some(show_external_link_dialog(
                        ctx,
                        dialog,
                        384.0,
                        palette,
                        language,
                    ));
                });
                (result.unwrap(), output)
            };
            // Let egui settle the centered modal size and position before sampling button rects.
            let _ = run_frame(dialog, vec![]);
            let (layout, _) = run_frame(dialog, vec![]);
            let rect = target(&layout);
            // Verify left-to-right order: Copy, Cancel, Open.
            assert!(layout.copy_rect.right() < layout.cancel_rect.left());
            assert!(layout.cancel_rect.right() < layout.open_rect.left());
            let pos = rect.center();
            let pointer = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            run_frame(dialog, vec![egui::Event::PointerMoved(pos)]);
            run_frame(dialog, vec![pointer(true)]);
            run_frame(dialog, vec![pointer(false)])
        }

        let mut copy_dialog = ExternalLinkDialog {
            url: REPOSITORY_URL,
            copied: false,
        };
        let (copy_result, copy_output) =
            click_button(Language::Japanese, |r| r.copy_rect, &mut copy_dialog);
        assert!(copy_dialog.copied);
        assert_eq!(copy_result.action, ExternalLinkAction::None);
        assert!(copy_output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(text) if text == REPOSITORY_URL)
        }));
        assert!(!copy_output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::OpenUrl(_))
        }));

        let mut cancel_dialog = ExternalLinkDialog {
            url: REPOSITORY_URL,
            copied: false,
        };
        let (cancel_result, cancel_output) =
            click_button(Language::Japanese, |r| r.cancel_rect, &mut cancel_dialog);
        assert_eq!(cancel_result.action, ExternalLinkAction::Close);
        assert!(!cancel_output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::OpenUrl(_))
        }));

        let mut open_dialog = ExternalLinkDialog {
            url: REPOSITORY_URL,
            copied: false,
        };
        let (open_result, open_output) =
            click_button(Language::Japanese, |r| r.open_rect, &mut open_dialog);
        assert_eq!(open_result.action, ExternalLinkAction::Open);
        assert!(open_output.platform_output.commands.iter().any(|command| {
            matches!(
                command,
                egui::OutputCommand::OpenUrl(open_url) if open_url.url == REPOSITORY_URL
            )
        }));
    }

    #[test]
    fn allowed_external_url_requires_https_without_nul() {
        assert!(is_allowed_external_url(REPOSITORY_URL));
        assert!(!is_allowed_external_url("http://github.com/kurokuru/PluseKeep"));
        assert!(!is_allowed_external_url("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_allowed_external_url("cmd.exe"));
        assert!(!is_allowed_external_url("https://github.com/\0bad"));
    }

    #[test]
    fn osc_format_picker_only_offers_current_formats() {
        assert_eq!(
            OSC_FORMAT_CHOICES,
            [OscFormat::Vrcosc, OscFormat::HrOsc, OscFormat::Custom]
        );
    }

    #[test]
    fn osc_format_labels_include_compatibility_in_every_language() {
        let cases = [
            (
                Language::Japanese,
                ["VRCOSC 互換", "hr-osc 互換", "カスタム"],
            ),
            (
                Language::English,
                ["VRCOSC compatible", "hr-osc compatible", "Custom"],
            ),
            (
                Language::SimplifiedChinese,
                ["VRCOSC 兼容", "hr-osc 兼容", "自定义"],
            ),
            (
                Language::TraditionalChinese,
                ["VRCOSC 相容", "hr-osc 相容", "自訂"],
            ),
            (
                Language::Korean,
                ["VRCOSC 호환", "hr-osc 호환", "사용자 지정"],
            ),
        ];
        for (language, expected) in cases {
            let actual = OSC_FORMAT_CHOICES.map(|format| osc_format_label(format, language));
            assert_eq!(actual, expected, "{language:?}");
        }
    }

    #[test]
    fn startup_fonts_can_render_the_first_pass_in_every_language() {
        for preference in Language::CHOICES {
            let ctx = Context::default();
            let language = configure(&ctx, preference, Language::Japanese);
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label(heading(language.text(Text::AppTitle), 22.0));
                    ui.label(heading(language.text(Text::Settings), 23.0));
                    ui.label(RichText::new("72").family(family("metric")));
                });
            });
            assert!(!output.shapes.is_empty(), "{language:?}");
        }
    }

    #[test]
    fn disconnected_button_stops_an_estimate_and_offers_connection_otherwise() {
        let mut state = Snapshot::default();
        assert_eq!(connection_button(&state), (Text::Connect, false));

        for link in [
            Link::Disconnected(ble::Error::Native("Signal lost".into())),
            Link::Retry(ble::Error::Native("Signal lost".into())),
        ] {
            state.link = link;
            state.reading = None;
            assert_eq!(connection_button(&state), (Text::Connect, false));
            state.reading = Some(Reading {
                bpm: 75,
                source: Source::Estimated,
            });
            assert_eq!(connection_button(&state), (Text::Stop, true));
        }

        state.link = Link::Connecting;
        assert_eq!(connection_button(&state), (Text::Stop, true));
        state.reading = None;
        assert_eq!(connection_button(&state), (Text::Disconnect, true));
        state.link = Link::Linked;
        assert_eq!(connection_button(&state), (Text::Disconnect, true));
    }

    #[test]
    fn device_picker_keeps_known_devices_visible_when_discovery_fails() {
        let device = |address| Device {
            address,
            random_address: false,
            name: format!("Device {address}"),
            paired_id: None,
        };
        let mut state = Snapshot {
            settings: Settings {
                device: Some(device(1)),
                ..Settings::default()
            },
            scan_error: Some(ble::Error::Native("Bluetooth is unavailable".into())),
            ..Snapshot::default()
        };
        let listed = |state: &Snapshot| {
            device_choices(state)
                .map(|(device, visible)| (device.address, visible))
                .collect::<Vec<_>>()
        };
        assert_eq!(listed(&state), vec![(1, true)]);

        state.device = Some(device(1));
        state.link = Link::Linked;
        assert_eq!(listed(&state), vec![(1, true)]);

        state.device = Some(device(2));
        state.link = Link::Connecting;
        state.devices = vec![
            Candidate {
                device: device(2),
                heart_monitor: false,
            },
            Candidate {
                device: device(3),
                heart_monitor: true,
            },
            Candidate {
                device: device(4),
                heart_monitor: false,
            },
        ];
        assert_eq!(
            listed(&state),
            vec![(2, true), (1, true), (3, true), (4, false)]
        );
    }

    #[test]
    fn software_renderer_draws_live_pulse_dashboard_at_150_percent_scale() {
        use crate::pulse::{Point, Reading};

        let ctx = Context::default();
        let language = configure(&ctx, Language::Japanese, Language::Japanese);
        let palette = theme::palette(ColorTheme::Black);
        let now = Instant::now();
        let reading = Reading {
            bpm: 78,
            source: Source::Live,
        };
        let state = Snapshot {
            link: Link::Linked,
            battery: Some(86),
            reading: Some(reading),
            points: (0..=60)
                .rev()
                .map(|age| Point {
                    time: now - Duration::from_secs(age),
                    reading,
                })
                .collect(),
            ..Snapshot::default()
        };
        let mut renderer = software::SoftwareRenderer::default();
        let mut buf = vec![0_u32; 672 * 1356];
        let mut elapsed = Duration::ZERO;
        let frames = 10;
        for frame in 0..frames {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(448.0, 904.0))),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(1.5),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(
                            Frame::new()
                                .fill(palette.background)
                                .inner_margin(Margin::symmetric(16, 16)),
                        )
                        .show(ctx, |ui| {
                            pulse_card::show(
                                ui,
                                &state,
                                now,
                                Some((frame as f32) / frames as f32),
                                palette,
                                language,
                            );
                        });
                },
            );
            renderer.apply_textures_delta(output.textures_delta);
            let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
            let start = Instant::now();
            renderer.render_to_bgra(
                &mut buf,
                672,
                1356,
                output.pixels_per_point,
                palette.background,
                &primitives,
            );
            elapsed += start.elapsed();
        }
        let bg = 0xFF00_0000
            | (u32::from(palette.background.r()) << 16)
            | (u32::from(palette.background.g()) << 8)
            | u32::from(palette.background.b());
        assert!(buf.iter().any(|&px| px != bg));
        eprintln!(
            "software rasterizer avg per frame (672x1356): {:.2} ms",
            elapsed.as_secs_f64() * 1000.0 / frames as f64
        );
    }
}
