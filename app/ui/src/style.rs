//! The look: neutrals tinted toward the icon's green-teal, one accent for what's on or chosen, and a few text roles.
use gpui::{prelude::FluentBuilder, *};
use gpui_component::theme::Theme;

/// The accent, also used for "on" in the floating panel.
pub const TEAL: u32 = 0x5fd3b8;
/// The dark ground of drawings and previews, in light mode too, since the lines are drawn light.
pub const INK: u32 = 0x111917;

fn c(h: f32, s: f32, l: f32) -> Hsla { hsla(h / 360.0, s / 100.0, l / 100.0, 1.0) }

/// Follows the system's light or dark appearance, then puts our colors and sizes over it.
pub fn apply(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
    Theme::update(cx, |t| {
        let dark = t.mode.is_dark();
        t.font_size = px(14.0);
        t.radius = px(6.0);
        t.radius_lg = px(10.0);
        let h = 170.0;
        let (bg, side, line, soft, soft_hover, soft_active, fg, muted, popover, track) = if dark {
            (c(h, 10.0, 8.0), c(h, 10.0, 10.5), c(h, 8.0, 18.0), c(h, 8.0, 14.0), c(h, 8.0, 17.0), c(h, 9.0, 20.0),
             c(165.0, 18.0, 93.0), c(h, 6.0, 64.0), c(h, 10.0, 11.5), c(h, 8.0, 26.0))
        } else {
            (c(h, 16.0, 98.5), c(h, 12.0, 95.5), c(h, 10.0, 87.0), c(h, 10.0, 93.5), c(h, 10.0, 90.5), c(h, 10.0, 88.0),
             c(175.0, 22.0, 11.0), c(h, 8.0, 37.0), c(h, 16.0, 99.5), c(h, 8.0, 80.0))
        };
        // On light ground the teal is darkened so text in it stays readable.
        let (accent, accent_hover, accent_active, on_accent) = if dark {
            (c(166.0, 57.0, 60.0), c(166.0, 57.0, 66.0), c(166.0, 50.0, 54.0), c(170.0, 30.0, 9.0))
        } else {
            (c(168.0, 72.0, 30.0), c(168.0, 72.0, 26.0), c(168.0, 72.0, 23.0), c(0.0, 0.0, 100.0))
        };
        t.background = bg;
        t.foreground = fg;
        t.border = line;
        t.input = line;
        t.sidebar = side;
        t.sidebar_border = line;
        t.sidebar_foreground = fg;
        t.title_bar = side;
        t.title_bar_border = line;
        t.muted = soft;
        t.muted_foreground = muted;
        t.secondary = soft;
        t.secondary_hover = soft_hover;
        t.secondary_active = soft_active;
        t.secondary_foreground = fg;
        t.accent = soft_hover;
        t.accent_foreground = fg;
        t.popover = popover;
        t.popover_foreground = fg;
        t.list_hover = soft_hover;
        t.list_active = soft_active;
        t.primary = accent;
        t.primary_hover = accent_hover;
        t.primary_active = accent_active;
        t.primary_foreground = on_accent;
        t.button_primary = accent;
        t.button_primary_hover = accent_hover;
        t.button_primary_active = accent_active;
        t.button_primary_foreground = on_accent;
        t.ring = accent;
        t.link = accent;
        t.slider_bar = accent;
        t.progress_bar = accent;
        t.switch = track;
        t.selection = accent.opacity(0.3);
    });
}

/// A page's title and what it is for.
pub fn page_head(title: impl Into<SharedString>, help: &'static str, muted: Hsla) -> Div {
    div().flex().flex_col().gap_1()
        .child(div().text_size(px(22.0)).line_height(px(28.0)).font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .child(div().max_w(px(560.0)).text_sm().text_color(muted).child(help))
}

/// A titled group of rows in one box. Related rows sit close; groups are spaced apart by the page.
pub fn group(title: &'static str, help: Option<&'static str>, rows: Vec<AnyElement>, border: Hsla, muted: Hsla) -> Div {
    div().flex().flex_col().gap_2()
        .child(div().flex().flex_col().gap_0p5().px_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(help.map(|h| div().max_w(px(560.0)).text_sm().text_color(muted).child(h))))
        .child(div().flex().flex_col().border_1().border_color(border).rounded_lg().overflow_hidden()
            .children(rows.into_iter().enumerate().map(|(i, r)| div().when(i > 0, |d| d.border_t_1().border_color(border)).child(r))))
}
