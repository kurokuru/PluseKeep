use super::{brand, theme::Palette};
use crate::i18n::{Language, Text};
use egui::{
    Align2, Area, Color32, Context, FontId, Id, Order, Rect, Sense, Stroke, StrokeKind, Ui,
    ViewportCommand, WidgetInfo, WidgetType, pos2, vec2,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
        Gdi::ScreenToClient,
    },
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, HTCAPTION, HTCLIENT, PostMessageW, SC_KEYMENU, WM_NCDESTROY,
            WM_NCHITTEST, WM_NCRBUTTONUP, WM_SYSCOMMAND,
        },
    },
};

// Windows 11's standard title bar height, in logical pixels.
pub(super) const HEIGHT: f32 = 32.0;
const BUTTON_WIDTH: f32 = 46.0;
const BUTTONS_WIDTH: f32 = 3.0 * BUTTON_WIDTH;
const ICON: Rect = Rect::from_min_max(pos2(8.0, 8.0), pos2(24.0, 24.0));

pub(super) fn show(
    ctx: &Context,
    window: &impl HasWindowHandle,
    palette: &Palette,
    language: Language,
) {
    let viewport = ctx.viewport_rect();
    let bar = Rect::from_min_size(viewport.min, vec2(viewport.width(), HEIGHT));
    let window = hwnd(window);
    if let Some(window) = window {
        // Re-registering the callback updates its scale for this window. No pointers are stored.
        let scale = ctx.pixels_per_point().to_bits() as usize;
        let _ = unsafe { SetWindowSubclass(window, Some(title_hit_test), 0, scale) };
    }
    let area = Area::new(Id::new("window_title_bar"))
        .order(Order::Foreground)
        .fixed_pos(bar.min)
        .constrain_to(bar)
        .default_size(bar.size())
        .sense(Sense::hover())
        .fade_in(false);
    ctx.move_to_top(area.layer());
    area.show(ctx, |ui| {
        ui.set_min_size(bar.size());
        ui.painter().rect_filled(bar, 0.0, palette.surface);
        let title = bar.with_max_x(bar.right() - BUTTONS_WIDTH);
        let icon = ICON.translate(bar.min.to_vec2());
        let icon_button = ui.interact(icon, Id::new("window_menu"), Sense::click());
        icon_button.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, language.text(Text::SystemMenu))
        });
        if (icon_button.clicked() || icon_button.secondary_clicked())
            && let Some(window) = window
        {
            show_system_menu(window);
        }

        let painter = ui.painter();
        brand::draw_logo(painter, icon, &super::theme::WHITE);
        if icon_button.has_focus() {
            painter.rect_stroke(
                icon.expand(2.0),
                4.0,
                Stroke::new(1.0_f32, palette.accent),
                StrokeKind::Inside,
            );
        }
        let title_rect = title.with_min_x(icon.right() + 8.0);
        painter.with_clip_rect(title_rect).text(
            title_rect.left_center(),
            Align2::LEFT_CENTER,
            language.text(Text::AppTitle),
            FontId::proportional(12.0),
            if ctx.input(|input| input.focused) {
                palette.text
            } else {
                palette.muted
            },
        );

        for (index, button) in [
            CaptionButton::Minimize,
            CaptionButton::Maximize,
            CaptionButton::Close,
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::from_min_size(
                pos2(title.right() + index as f32 * BUTTON_WIDTH, bar.top()),
                vec2(BUTTON_WIDTH, HEIGHT),
            );
            button.show(ui, rect, palette, language);
        }
    });
}

#[derive(Clone, Copy, Hash)]
enum CaptionButton {
    Minimize,
    Maximize,
    Close,
}

impl CaptionButton {
    fn show(self, ui: &Ui, rect: Rect, palette: &Palette, language: Language) {
        let (label, command) = match self {
            Self::Minimize => (Text::Minimize, Some(ViewportCommand::Minimized(true))),
            Self::Maximize => (Text::Maximize, None),
            Self::Close => (Text::Close, Some(ViewportCommand::Close)),
        };
        let enabled = command.is_some();
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, Id::new(("caption_button", self)), sense);
        response
            .widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, language.text(label)));
        let painter = ui.painter();
        let hovered = enabled && (response.hovered() || response.is_pointer_button_down_on());
        let mut color = if !enabled {
            palette.muted.gamma_multiply(0.5)
        } else if ui.input(|input| input.focused) {
            palette.text
        } else {
            palette.muted
        };
        if hovered {
            let fill = match self {
                Self::Close => {
                    color = Color32::WHITE;
                    Color32::from_rgb(0xc4, 0x2b, 0x1c)
                }
                _ => palette.control,
            };
            painter.rect_filled(rect, 0.0, fill);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(2.0),
                2.0,
                Stroke::new(1.0_f32, palette.accent),
                StrokeKind::Inside,
            );
        }

        let glyph = Rect::from_center_size(rect.center(), vec2(10.0, 10.0));
        let stroke = Stroke::new(1.0_f32, color);
        match self {
            Self::Minimize => {
                painter.hline(glyph.x_range(), glyph.center().y, stroke);
            }
            Self::Maximize => {
                painter.rect_stroke(glyph, 1.0, stroke, StrokeKind::Inside);
            }
            Self::Close => {
                painter.line_segment([glyph.left_top(), glyph.right_bottom()], stroke);
                painter.line_segment([glyph.right_top(), glyph.left_bottom()], stroke);
            }
        }
        if response.clicked()
            && let Some(command) = command
        {
            ui.ctx().send_viewport_cmd(command);
        }
    }
}

fn hwnd(window: &impl HasWindowHandle) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    Some(HWND(handle.hwnd.get() as *mut _))
}

pub(super) fn round_corners(window: &impl HasWindowHandle) {
    if let Some(hwnd) = hwnd(window) {
        let preference = DWMWCP_ROUND;
        // The handle belongs to this window, and older Windows versions can ignore the preference.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const preference).cast(),
                size_of_val(&preference) as u32,
            )
        };
    }
}

unsafe extern "system" fn title_hit_test(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    scale: usize,
) -> LRESULT {
    // Windows supplies this live window handle when calling the subclass procedure.
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(window, Some(title_hit_test), subclass) };
    }
    if message == WM_NCRBUTTONUP && wparam.0 == HTCAPTION as usize {
        show_system_menu(window);
        return LRESULT(0);
    }
    let result = unsafe { DefSubclassProc(window, message, wparam, lparam) };
    if message != WM_NCHITTEST || result.0 != HTCLIENT as isize {
        return result;
    }

    // WM_NCHITTEST packs signed screen coordinates, including on monitors left of the primary.
    let mut cursor = POINT {
        x: lparam.0 as i16 as i32,
        y: (lparam.0 >> 16) as i16 as i32,
    };
    let mut client = RECT::default();
    if !unsafe { ScreenToClient(window, &mut cursor) }.as_bool()
        || unsafe { GetClientRect(window, &mut client) }.is_err()
    {
        return result;
    }
    let scale = f32::from_bits(scale as u32);
    let cursor = pos2(cursor.x as f32 / scale, cursor.y as f32 / scale);
    let title_width = client.right as f32 / scale - BUTTONS_WIDTH;
    if (0.0..HEIGHT).contains(&cursor.y)
        && (0.0..title_width).contains(&cursor.x)
        && !ICON.contains(cursor)
    {
        // Let Windows handle dragging on the caption.
        LRESULT(HTCAPTION as isize)
    } else {
        result
    }
}

fn show_system_menu(window: HWND) {
    // Send the system menu command used by Alt+Space to this window.
    let _ = unsafe {
        PostMessageW(
            Some(window),
            WM_SYSCOMMAND,
            WPARAM(SC_KEYMENU as usize),
            LPARAM(b' ' as isize),
        )
    };
}
