//! Small stateless building blocks shared by every pane.

use gpui::{
    AnimationExt, BoxShadow, Div, FontWeight, Hsla, Pixels, Rems, SharedString, Stateful, Svg,
    Window, div, point, prelude::*, px, rems, svg,
};

// ------------------------------------------------------------------ interface zoom
//
// The interface is laid out in design points: its size at 100%. Every window draws them
// through GPUI's rem (`apply_zoom` sets it to 16 design points at the zoom), so sizes made
// with `dp` grow and shrink with Settings › Appearance › Interface size. What arrives from
// the screen (pointer positions, measured bounds) is in screen points: `from_screen` turns
// it into design points, and `to_screen` turns design points into what takes only screen
// points (window sizes, scroll offsets, shadows).

/// The interface's scale, as `f32` bits (1.0 until the settings say otherwise).
static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// The interface's scale (1 is its own size).
pub fn zoom() -> f32 {
    f32::from_bits(ZOOM.load(std::sync::atomic::Ordering::Relaxed))
}

/// Sets the scale every window draws at from its next frame.
pub fn set_zoom(zoom: f32) {
    ZOOM.store(zoom.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// The main window's smallest size, in design points: narrow enough for half of a
/// 1920-wide screen (tiling, split view), with the sidebar and the list at their widths and
/// the reading pane taking what is left. In screen points it grows with the zoom, so a large
/// interface size is offered only where it fits (`sizes_that_fit`). Tiling window managers
/// on Linux make it smaller still: the panes then give way (`list::Narrow`).
pub const MIN_WINDOW: (f32, f32) = (900., 720.);

/// Whether the main window at its smallest fits `room` (screen points) at `percent`.
fn fits(percent: u16, room: gpui::Size<Pixels>) -> bool {
    let zoom = f32::from(percent) / 100.;
    MIN_WINDOW.0 * zoom <= f32::from(room.width) && MIN_WINDOW.1 * zoom <= f32::from(room.height)
}

/// The interface sizes on offer (percent) on a screen with `room`: 100% and smaller always,
/// a larger one only where the main window at its smallest fits; all of them when the
/// screen is not known.
pub fn sizes_that_fit(room: Option<gpui::Size<Pixels>>) -> Vec<u16> {
    crate::settings::ZOOM_STEPS
        .into_iter()
        .filter(|&step| step <= 100 || room.is_none_or(|room| fits(step, room)))
        .collect()
}

/// The zoom to draw at: the size picked (`wanted`), or the largest that fits below it on a
/// screen with `room`. What was picked stays saved, for a larger screen.
pub fn zoom_that_fits(wanted: f32, room: Option<gpui::Size<Pixels>>) -> f32 {
    let wanted = (wanted * 100.).round() as u16;
    let step = sizes_that_fit(room)
        .into_iter()
        .filter(|&step| step <= wanted)
        .max()
        .unwrap_or(wanted);
    f32::from(step) / 100.
}

thread_local! {
    /// The display the main window was last drawn on (`note_main_display`).
    static MAIN_DISPLAY: std::cell::Cell<Option<gpui::DisplayId>> =
        const { std::cell::Cell::new(None) };
}

/// Notes the display the main window is on (as it draws and moves), so the room for the
/// interface sizes is known without asking the window, which may be busy.
pub fn note_main_display(display: Option<gpui::DisplayId>) {
    MAIN_DISPLAY.with(|d| d.set(display));
}

/// The room on the screen the main window is on (or, before it first draws, the one it
/// reopens on), in screen points.
pub fn main_screen_room(cx: &gpui::App) -> Option<gpui::Size<Pixels>> {
    let display = MAIN_DISPLAY.with(|d| d.get()).or_else(|| {
        let saved = crate::window_frame::load()?;
        cx.displays()
            .into_iter()
            .find(|d| d.uuid().is_ok_and(|id| id.to_string() == saved.display))
            .map(|d| d.id())
    });
    crate::popup::usable_size(display, cx)
}

/// Draws at the size picked, or the largest that fits the main window's screen below it.
pub fn set_zoom_to_fit(wanted: f32, cx: &gpui::App) {
    let room = main_screen_room(cx);
    set_zoom(zoom_that_fits(wanted, room));
}

/// A colour to pick: none first (a dashed ring: the app's own, or a label's automatic
/// one), then each of `label_colors::PALETTE`, the one `picked` ringed. They wrap onto
/// another line where the row is too narrow. `on_pick(color)` makes each one's click.
pub fn color_swatches(
    t: &crate::theme::Theme,
    id: &'static str,
    picked: Option<&str>,
    mut on_pick: impl FnMut(
        Option<&'static str>,
    )
        -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> Div {
    let colors = std::iter::once(None).chain(
        nimbra_core::label_colors::PALETTE
            .iter()
            .map(|(_, color)| Some(*color)),
    );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(dp(6.))
        .children(colors.enumerate().map(|(n, color)| {
            let selected = picked == color;
            let dot = div().size(dp(20.)).rounded_full();
            let dot = match color {
                // As it is, also in Mono: it is the colour Gmail shows.
                Some(color) => dot.when_some(crate::theme::hex_color(color), |d, c| d.bg(c)),
                None => dot.border_1().border_dashed().border_color(t.text3),
            };
            let click = on_pick(color);
            div()
                .id((id, n))
                .size(dp(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .when(selected, |d| d.border_1().border_color(t.text))
                .child(dot)
                .on_click(move |event, window, cx| click(event, window, cx))
        }))
}

/// A size in design points: `n` points at 100%, scaled with the interface zoom.
pub fn dp(n: f32) -> Rems {
    rems(n / 16.)
}

/// A regular window's options: titled, its content under a transparent title bar, with
/// the traffic lights `traffic_lights` points in from its top left. Each window adds what
/// is its own (a minimum size, a background) with `..app_window(…)`.
pub fn app_window(
    title: impl Into<SharedString>,
    bounds: gpui::WindowBounds,
    display_id: Option<gpui::DisplayId>,
    traffic_lights: f32,
) -> gpui::WindowOptions {
    gpui::WindowOptions {
        window_bounds: Some(on_wayland_at_origin(bounds)),
        display_id,
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(title.into()),
            // Off a Mac, the system's own title bar for now: GPUI leaves the minimize,
            // maximize and close buttons to the app when it is transparent.
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(gpui::point(px(traffic_lights), px(traffic_lights))),
        }),
        // Linux: the window's class, which the dock matches to Nimbra's desktop file.
        app_id: cfg!(target_os = "linux").then(|| "com.riangle.nimbra".to_string()),
        window_decorations: crate::csd::requested(),
        ..Default::default()
    }
}

/// The main window's background: blurred on a Mac, where the sidebar lets the desktop
/// through. Opaque elsewhere, where the sidebar is solid (`theme::SIDEBAR_ALPHA`) and nothing
/// shows through, so the system is told no pixel of it is see-through.
///
/// Windows draws the window without DirectComposition (`GPUI_DISABLE_DIRECT_COMPOSITION`,
/// for WebView2), so its content is opaque whatever this says: blurred, only the system's
/// title bar took the acrylic, and over a light desktop it turned pale under the white
/// buttons dark mode gives it, which then could not be seen.
pub fn main_window_background() -> gpui::WindowBackgroundAppearance {
    if cfg!(target_os = "macos") {
        gpui::WindowBackgroundAppearance::Blurred
    } else {
        gpui::WindowBackgroundAppearance::Opaque
    }
}

/// Under everything a window draws on Wayland: `color`, a point past its right and bottom
/// edges. At a fractional scale a window's last row or column of pixels can be half in it
/// (751 points at 1.5 are 1126.5 pixels, in a buffer of 1127), and what the window draws
/// covers only that half: the rest was the cleared buffer, a dark line along the edge (or
/// the desktop through a see-through window). Its first child, behind the rest. Nothing on
/// X11, a Mac or Windows, where a window is a whole number of pixels.
pub fn backdrop(color: Hsla) -> Option<gpui::AnyElement> {
    crate::session::wayland().then(|| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .right(px(-1.))
            .bottom(px(-1.))
            .bg(color)
            .into_any_element()
    })
}

/// On Wayland the compositor places a window, and GPUI's bounds keep the place asked for:
/// asked for at 0, 0, every window's own points are the same as its "screen" ones, so a
/// pop-up placed by its window's bounds plus a point in it lands on that point
/// (`popup::open`). Elsewhere as given.
fn on_wayland_at_origin(bounds: gpui::WindowBounds) -> gpui::WindowBounds {
    if !crate::session::wayland() {
        return bounds;
    }
    let at_origin =
        |b: gpui::Bounds<Pixels>| gpui::Bounds::new(gpui::point(px(0.), px(0.)), b.size);
    match bounds {
        gpui::WindowBounds::Windowed(b) => gpui::WindowBounds::Windowed(at_origin(b)),
        gpui::WindowBounds::Maximized(b) => gpui::WindowBounds::Maximized(at_origin(b)),
        gpui::WindowBounds::Fullscreen(b) => gpui::WindowBounds::Fullscreen(at_origin(b)),
    }
}

/// A PNG (bundled with the app, or made by it) as an image to draw.
pub fn png(bytes: &[u8]) -> std::sync::Arc<gpui::Image> {
    std::sync::Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Png,
        bytes.to_vec(),
    ))
}

/// Design points as screen points, for what takes only those.
pub fn to_screen(n: f32) -> Pixels {
    px(n * zoom())
}

/// Screen points (a pointer's position, measured bounds) as design points.
pub fn from_screen(p: Pixels) -> f32 {
    f32::from(p) / zoom()
}

/// Draws this window at the interface zoom: called first in each window's `render`.
pub fn apply_zoom(window: &mut Window) {
    window.set_rem_size(px(16. * zoom()));
}

use crate::theme::{MONO, Theme, Tone, c, gradient};

/// Nimbra's name as its logo: Instrument Serif's letters, outlined (so the font is not
/// shipped for it), as the About page shows it.
pub fn wordmark(color: Hsla) -> Svg {
    svg()
        .path("icons/wordmark.svg")
        .w(dp(114.))
        .h(dp(33.))
        .flex_none()
        .text_color(color)
}

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(dp(size))
        .flex_none()
        .text_color(color)
}

/// An icon turning round once every `period` for as long as it is shown, a spinner. GPUI
/// turns it in the frame it already has: nothing else is laid out or drawn again for it, so
/// it costs next to nothing (an animation would draw the whole window each frame).
pub fn spinning(icon: Svg, period: std::time::Duration) -> Svg {
    icon.with_timed_transformation(gpui::TimedTransformation::rotation(
        period,
        gpui::Transformation::default(),
    ))
}

/// A window's top bar with its 1pt bottom border. The 50pt above the border centre what is in
/// it on y = 25, the line of the traffic lights, with the same space above and below.
pub const TOP_BAR: f32 = 51.;

/// `TOP_BAR` in design points: the traffic lights don't zoom, so the bar they line up with
/// keeps its 51 screen points whatever the interface zoom.
pub fn top_bar() -> f32 {
    TOP_BAR / zoom()
}

pub fn mono(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .font_family(MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_size(dp(11.))
        .line_height(dp(14.))
        .text_color(color)
        .flex_none()
        .child(text.into())
}

pub fn overline(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .font_family(MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_size(dp(10.))
        .line_height(dp(12.))
        .text_color(color)
        .child(text.into())
}

pub fn meta(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .text_size(dp(12.))
        .line_height(dp(16.))
        .text_color(color)
        .child(text.into())
}

pub fn kbd(t: &Theme, key: &str) -> Div {
    div()
        .flex()
        .flex_none()
        .justify_center()
        .min_w(dp(18.))
        .px(dp(5.))
        .py(dp(2.))
        .rounded(dp(5.))
        .bg(t.kbd_bg)
        .border_1()
        .border_color(t.kbd_border)
        .child(key_label(key, t.text2))
}

/// A key hint as `mono` text, its key symbols drawn as icons the letters' height: Geist
/// Mono has no ⌘, ⌥ or ⌃, so they came from a fallback font, smaller than the letters
/// and off their line, and its own ⇧, ↵, ⌫ and arrows don't match them.
fn key_label(key: &str, color: Hsla) -> Div {
    // A hair between the symbols, and between them and the letters (⇧⌘↵, ⇧Space), as the
    // Mac's menus space them.
    let mut row = div().flex().flex_none().items_center().gap(dp(1.5));
    let mut run = String::new();
    for ch in crate::shortcuts::shown(key).chars() {
        let Some(name) = key_symbol(ch) else {
            run.push(ch);
            continue;
        };
        if !run.is_empty() {
            row = row.child(mono(std::mem::take(&mut run), color));
        }
        // On the letters' line: GPUI sets Geist Mono's capitals a little above the middle of
        // the line the icons are centred on, but not on a Mac, where a glyph centred on the
        // line already sits on the capitals' middle (measured: lifting it 1pt left it 1pt high).
        let up = if cfg!(target_os = "macos") { 0. } else { 0.5 };
        row = row.child(icon(name, 11., color).relative().top(dp(-up)));
    }
    if !run.is_empty() {
        row = row.child(mono(run, color));
    }
    row
}

/// The icon a key hint draws for a key symbol (`key_label`), if `ch` is one.
pub fn key_symbol(ch: char) -> Option<&'static str> {
    Some(match ch {
        '⌘' => "key-command",
        '⇧' => "key-shift",
        '⌥' => "key-option",
        '⌃' => "up",
        '↵' => "key-enter",
        '⌫' => "key-backspace",
        '⌦' => "key-delete",
        '⇥' => "key-tab",
        '↑' => "key-up",
        '↓' => "key-down",
        '←' => "key-left",
        '→' => "key-right",
        _ => return None,
    })
}

pub fn avatar(tone: Tone, initials: &str, size: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(dp(size))
        .rounded_full()
        .bg(tone.gradient())
        .border_1()
        .border_color(c(0xffffff, 0.18))
        .text_size(dp(size * 0.37))
        .line_height(dp(size * 0.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(gpui::white())
        .child(initials.to_string())
}

/// The hairline on an avatar's edge, as a ring to lay over a picture of `size` points
/// (the initials' circle has it as its border, `avatar`). A ring rather than a border on
/// the picture's own box, which would move the picture in by its width at the top and
/// left, off centre.
pub fn avatar_ring(size: f32) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size(dp(size))
        .rounded_full()
        .border_1()
        .border_color(c(0xffffff, 0.18))
}

pub fn pill(t: &Theme, label: &str, dot: Hsla) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(dp(6.))
        .pl(dp(7.))
        .pr(dp(9.))
        .py(dp(2.))
        .rounded_full()
        .bg(t.hover)
        .border_1()
        .border_color(t.border)
        .child(div().size(dp(6.)).rounded_full().bg(dot))
        .child(meta(label.to_string(), t.text2))
}

/// What a thread's row says is attached, for `attachment_pill`: a calendar invitation
/// (`Row::has_invite`) and files (`Row::has_attachments`). Not known counts as none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attached {
    pub invite: bool,
    pub files: bool,
}

impl Attached {
    pub fn of(row: &nimbra_core::listing::Row) -> Self {
        Attached {
            invite: row.has_invite == Some(true),
            files: row.has_attachments == Some(true),
        }
    }

    pub fn any(self) -> bool {
        self.invite || self.files
    }

    /// How many glyphs it shows: a calendar, a paperclip, or both.
    pub fn glyphs(self) -> f32 {
        f32::from(u8::from(self.invite) + u8::from(self.files))
    }

    /// How wide `attachment_pill` is, in points: its padding, glyphs and border, to make
    /// room for it before the subject is cut.
    pub fn width(self) -> f32 {
        let glyphs = self.glyphs();
        6. + 12. * glyphs + ATTACHED_GAP * (glyphs - 1.).max(0.) + 6. + 2.
    }
}

/// The space between the calendar and the paperclip in `attachment_pill`, and beside a
/// message's time.
pub const ATTACHED_GAP: f32 = 4.;

/// A thread's invitation and attached files, right after its subject: `pill`'s height,
/// radius and border with a calendar, then a paperclip, as `what` has them, and no colour
/// of its own (no dot, no count).
pub fn attachment_pill(t: &Theme, what: Attached) -> Div {
    div()
        // Half a point up, as `pill` beside the sender: GPUI sets Geist a little low in its
        // line, so centred on the line the paperclip read under the subject's capitals and
        // digits. The same in the list and search.
        .relative()
        .top(dp(-0.5))
        .flex()
        .flex_none()
        .items_center()
        .px(dp(6.))
        .py(dp(2.))
        .rounded_full()
        .bg(t.hover)
        .border_1()
        .border_color(t.border)
        // As tall as `pill`'s words, so both pills are one height.
        .child(
            div()
                .flex()
                .items_center()
                .gap(dp(ATTACHED_GAP))
                .h(dp(16.))
                .when(what.invite, |d| d.child(icon("calendar", 12., t.text2)))
                .when(what.files, |d| d.child(icon("clip", 12., t.text2))),
        )
}

/// A button's icon colours, at rest and under the pointer: trash is red in both.
pub fn icon_colors(t: &Theme, name: &str) -> (Hsla, Hsla) {
    if name == "trash" {
        (t.red, t.red)
    } else {
        (t.text2, t.text)
    }
}

/// A square icon button. On hover the background lights up and the icon brightens; give it
/// an id and `.press(t)` for the pressed state.
pub fn icon_button(t: &Theme, name: &str) -> Div {
    icon_button_nudged(t, name, 0., 0.)
}

/// `icon_button` with its glyph moved by `dx`, `dy` points in the box, for a glyph whose
/// weight is off its middle (the send plane's tip pulls it up and right).
pub fn icon_button_nudged(t: &Theme, name: &str, dx: f32, dy: f32) -> Div {
    let hover = t.hover;
    let (rest, bright) = icon_colors(t, name);
    div()
        .group("icon-button")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(dp(30.))
        .rounded(dp(8.))
        .cursor_pointer()
        .own_press()
        .hover(move |s| s.bg(hover))
        .child(
            icon(name, 16., rest)
                .relative()
                .left(dp(dx))
                .top(dp(dy))
                .group_hover("icon-button", move |s| s.text_color(bright)),
        )
}

/// Whether the keyboard moved the focus last (Tab, the arrows), rather than a click: the
/// focus ring shows only then, as macOS and Windows do. A mouse down turns it off.
static KEYBOARD_FOCUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn keyboard_focus() -> bool {
    KEYBOARD_FOCUS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Sets `keyboard_focus`; whether it changed.
pub fn set_keyboard_focus(on: bool) -> bool {
    KEYBOARD_FOCUS.swap(on, std::sync::atomic::Ordering::Relaxed) != on
}

/// A control keeps a left press to itself: it never reaches what holds the control. Two
/// quick clicks on a button in a top bar are not a double-click on the title bar
/// (`app::drag_or_zoom`, which would zoom the window), and a press on a button in a row
/// neither picks nor drags the row.
pub trait OwnPress: InteractiveElement + Sized {
    fn own_press(self) -> Self {
        self.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
}

impl<E: InteractiveElement> OwnPress for E {}

/// The pressed look for anything clickable, so a click is felt the moment it lands.
pub trait Press {
    /// Icon buttons, rows and menu items: a firmer background while held.
    fn press(self, t: &Theme) -> Self;
    /// Text buttons (their own colours stay): dimmed a little while held.
    fn press_soft(self) -> Self;
}

impl Press for Stateful<Div> {
    fn press(self, t: &Theme) -> Self {
        let held = t.selected;
        self.active(move |s| s.bg(held))
    }

    fn press_soft(self) -> Self {
        self.active(|s| s.opacity(0.72))
    }
}

pub fn shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), to_screen(y)),
        blur_radius: to_screen(blur),
        spread_radius: to_screen(spread),
        inset: false,
    }
}

/// A dialog's row of buttons: `leading` alone at the left (a way out that throws away, as
/// Discard), and `trailing` together at the right (Cancel, then what the dialog is for).
/// Where the dialog is too narrow for one row, the trailing buttons go to a line of their
/// own under it, still at the right, and wrap there too if they must: never cut off.
pub fn dialog_buttons(
    leading: Option<gpui::AnyElement>,
    trailing: impl IntoIterator<Item = gpui::AnyElement>,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(dp(8.))
        .children(leading)
        .child(
            div()
                .ml_auto()
                .flex()
                .flex_wrap()
                .justify_end()
                .items_center()
                .gap(dp(8.))
                .children(trailing),
        )
}

pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
}

pub fn button(t: &Theme, kind: ButtonKind, label: &str, key: Option<&str>) -> Div {
    let base = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(dp(8.))
        .pl(dp(14.))
        .pr(dp(if key.is_some() { 10. } else { 14. }))
        .py(dp(6.))
        .rounded(dp(9.))
        .cursor_pointer()
        .own_press()
        .font_weight(FontWeight::SEMIBOLD);
    let (hover, strong, selected) = (t.hover, t.border_strong, t.selected);
    match kind {
        ButtonKind::Primary => base
            // Brighter on hover, eased in and out by `glow`.
            .bg(primary_fill(0.))
            .text_color(gpui::white())
            .child(label.to_string())
            .children(key.map(|k| {
                div()
                    .px(dp(5.))
                    .py(dp(2.))
                    .rounded(dp(5.))
                    .bg(c(0xffffff, 0.18))
                    .child(key_label(k, gpui::white()))
            })),
        ButtonKind::Secondary => base
            .bg(t.hover)
            .border_1()
            .border_color(t.border_strong)
            .hover(move |s| s.bg(selected).border_color(strong))
            .text_color(t.text)
            .child(label.to_string())
            .children(key.map(|k| kbd(t, k))),
        ButtonKind::Ghost => base
            .hover(move |s| s.bg(hover))
            .text_color(t.text)
            .child(label.to_string())
            .children(key.map(|k| kbd(t, k))),
    }
}

/// The primary button's gradient, from at rest (0) to hovered (1): brighter on hover,
/// inside the button. (A glow around it would spill onto whatever is behind.)
pub fn primary_fill(level: f32) -> gpui::Background {
    // A fifth of the way to white when hovered.
    let mix = |rest: u32| {
        let a = gpui::rgb(rest);
        let lerp = |x: f32| x + (1. - x) * 0.21 * level;
        gpui::Hsla::from(gpui::Rgba {
            r: lerp(a.r),
            g: lerp(a.g),
            b: lerp(a.b),
            a: 1.,
        })
    };
    let (from, to) = crate::theme::primary();
    gradient(90., mix(from), mix(to))
}

/// A progress bar's fill: the primary buttons' gradient; in Custom, its accent alone; in
/// Mono, whose buttons are dark grey, the text colour, so the bar shows on a dark card as
/// on a light one.
pub fn bar_fill(t: &Theme) -> gpui::Background {
    match crate::theme::colors() {
        crate::theme::Colors::Mono => t.text.into(),
        crate::theme::Colors::Custom => c(crate::theme::primary().0, 1.).into(),
        _ => primary_fill(0.),
    }
}

/// A progress bar `height` tall, its fill moving smoothly from `from` to `to` (each done of
/// all; `id` names the bar), not jumping.
pub fn progress_bar(t: &Theme, id: &'static str, (from, to): (f32, f32), height: f32) -> Div {
    let (from, to) = (from.clamp(0., 1.), to.clamp(0., 1.));
    div()
        .w_full()
        .h(dp(height))
        .rounded_full()
        .bg(t.hover)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(bar_fill(t))
                .with_animation(
                    gpui::ElementId::NamedInteger(id.into(), u64::from(to.to_bits())),
                    gpui::Animation::new(std::time::Duration::from_millis(1200))
                        .with_easing(gpui::ease_in_out),
                    move |fill, delta| fill.w(gpui::relative(from + (to - from) * delta)),
                ),
        )
}

/// Each primary button's glow, by key: whether the pointer is on it, and the fade toward
/// that (from `from`, since `since`).
#[derive(Clone, Copy, Default)]
struct Glow {
    hovered: bool,
    from: f32,
    since: Option<std::time::Instant>,
}

impl Glow {
    /// The glow's level now, 0 to 1, and whether it is still fading.
    fn level(&self) -> (f32, bool) {
        let to = if self.hovered { 1. } else { 0. };
        let Some(since) = self.since else {
            return (to, false);
        };
        let t = (since.elapsed().as_secs_f32() / GLOW_TIME.as_secs_f32()).min(1.);
        let eased = 1. - (1. - t).powi(3);
        (self.from + (to - self.from) * eased, t < 1.)
    }
}

thread_local! {
    static GLOWS: std::cell::RefCell<std::collections::HashMap<&'static str, Glow>> =
        Default::default();
}

const GLOW_TIME: std::time::Duration = std::time::Duration::from_millis(220);

/// Tells a primary button's glow whether the pointer is on it. For a button that has its
/// own hover listener (one per element); others use `glow`, which listens itself.
pub fn glow_hovered(key: &'static str, hovered: bool, window: &mut gpui::Window) {
    GLOWS.with_borrow_mut(|glows| {
        let glow = glows.entry(key).or_default();
        if glow.hovered != hovered {
            *glow = Glow {
                hovered,
                from: glow.level().0,
                since: Some(std::time::Instant::now()),
            };
        }
    });
    window.refresh();
}

/// A primary button whose glow brightens and fades over a moment instead of jumping, from
/// wherever it is when the pointer comes or goes. `key` names it for its whole life.
///
/// The fade is timed by the clock, not by an animation element: one keyed by the hover's
/// changes would give the button a new identity as the pointer arrives, and a click whose
/// press and release land on two identities is lost.
pub fn glow(button: Stateful<Div>, key: &'static str, listen: bool) -> Stateful<Div> {
    let now = GLOWS.with_borrow(|glows| glows.get(key).copied().unwrap_or_default());
    let (level, fading) = now.level();
    let button = if listen {
        button.on_hover(move |hovered, window, _| glow_hovered(key, *hovered, window))
    } else {
        button
    };
    // A button gone while hovered (Send closes the message) is not hovered when it is back:
    // whenever it is drawn, where the pointer really is wins.
    button.relative().bg(primary_fill(level)).child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if now.hovered && !bounds.contains(&window.mouse_position()) {
                    // At rest at once: nobody saw it leave.
                    GLOWS.with_borrow_mut(|glows| {
                        glows.insert(key, Glow::default());
                    });
                    window.refresh();
                } else if fading {
                    window.request_animation_frame();
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

/// Builds the tooltip for a button. Pass an empty `key` when there is no shortcut.
pub fn tip(
    dark: bool,
    label: impl Into<SharedString>,
    key: impl Into<SharedString>,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let (label, key) = (label.into(), key.into());
    move |window, cx| crate::tooltip::build(dark, label.clone(), key.clone(), window, cx)
}

// ------------------------------------------------------------------ loading line

/// Whether a loading line shows, and for how long. A load that is over quickly never shows
/// it (`SHOW_AFTER`), and one that shows stays a moment at least (`SHOWN_FOR`), so a fast
/// load does not flicker it on and off. Once the load is over, the bar finishes the pass it
/// is on, out past the right edge, and only then does the line go.
#[derive(Default)]
pub struct LoadingLine {
    /// Loading since then (whether shown yet or not).
    since: Option<std::time::Instant>,
    /// Shown since then; the bar's first pass began then too. Its position is worked out
    /// from this, never from an animation's own state, so nothing (a redraw, the line
    /// moving in the tree) sends it back to the start before it has crossed the line.
    shown: Option<std::time::Instant>,
    /// The load is over: the line goes then, when the bar's pass ends.
    until: Option<std::time::Instant>,
    /// Waits this long before it shows, when longer than `SHOW_AFTER` (`patient`).
    show_after: Option<std::time::Duration>,
}

/// How long a load runs before its line shows.
const SHOW_AFTER: std::time::Duration = std::time::Duration::from_millis(150);
/// How long a line that showed stays, however soon the load is over.
const SHOWN_FOR: std::time::Duration = std::time::Duration::from_millis(600);
/// How long the strip under the bar takes to fade in, and out at the end of the last pass.
const LINE_FADE: std::time::Duration = std::time::Duration::from_millis(250);
/// One pass of the bar, from wholly off the left edge to wholly off the right one.
const PASS: std::time::Duration = std::time::Duration::from_millis(1400);
/// The bar's width, as a share of the line's.
const BAR: f32 = 0.45;
/// How far past each edge a pass starts and ends, so the bar's slow start and end happen
/// out of sight and what shows of it moves evenly.
const PAST_EDGE: f32 = 0.15;

impl LoadingLine {
    /// A line that shows only for a load that takes a while (`after`): one where a quick
    /// switch (an account, a tab) should never flash it.
    pub fn patient(after: std::time::Duration) -> Self {
        LoadingLine {
            show_after: Some(after),
            ..Default::default()
        }
    }

    /// Whether it is showing (the bar is on the line).
    pub fn showing(&self) -> bool {
        self.shown.is_some()
    }

    /// Called each frame with whether something is loading now. True while a frame is
    /// wanted for the line to change (to show, or to stop showing) on its own. While the
    /// line shows, its animation asks for the frames.
    pub fn update(&mut self, loading: bool) -> bool {
        let now = std::time::Instant::now();
        if loading {
            // Back before the line went: it goes on, the bar on the same pass.
            self.until = None;
            let since = *self.since.get_or_insert(now);
            if self.shown.is_none() && since.elapsed() >= self.show_after.unwrap_or(SHOW_AFTER) {
                self.shown = Some(now);
            }
            return self.shown.is_none();
        }
        self.since = None;
        let Some(shown) = self.shown else {
            return false;
        };
        let until = match self.until {
            Some(until) => until,
            None if now.saturating_duration_since(shown) < SHOWN_FOR => return true,
            None => *self.until.insert(Self::pass_end(shown, now)),
        };
        if now >= until {
            self.shown = None;
            self.until = None;
        }
        false
    }

    /// When the pass the bar is on at `now` ends, with the bar wholly past the right edge.
    fn pass_end(origin: std::time::Instant, now: std::time::Instant) -> std::time::Instant {
        let passes = now.saturating_duration_since(origin).as_nanos() / PASS.as_nanos() + 1;
        origin + PASS * passes as u32
    }

    /// The bar's left edge at `now`, as a share of the line's width: it goes one way only,
    /// from past the left edge to past the right one, and a pass starts again only once
    /// the last one has wholly left the line.
    fn bar_left(origin: std::time::Instant, now: std::time::Instant) -> f32 {
        let pass = PASS.as_secs_f32();
        let p = (now.saturating_duration_since(origin).as_secs_f32() % pass) / pass;
        let eased = 0.5 - 0.5 * (std::f32::consts::PI * p).cos();
        let (from, to) = (-BAR - PAST_EDGE, 1. + PAST_EDGE);
        from + (to - from) * eased
    }

    /// The strip under the bar: it fades in as the line shows, and out as the last pass
    /// ends (the bar is past the edge by then).
    fn strip_opacity(
        shown: std::time::Instant,
        until: Option<std::time::Instant>,
        now: std::time::Instant,
    ) -> f32 {
        let fade = LINE_FADE.as_secs_f32();
        let fade_in = (now.saturating_duration_since(shown).as_secs_f32() / fade).min(1.);
        let fade_out = until.map_or(1., |at| {
            (at.saturating_duration_since(now).as_secs_f32() / fade).min(1.)
        });
        fade_in.min(fade_out)
    }

    /// The thin line on a toolbar's bottom border: a bar glides along it, from one edge to
    /// the other, while something loads. Placed just under the border, it takes no room:
    /// its 2pt strip lies over the border, so nothing below it moves and no gap shows.
    /// `id` names its animation.
    pub fn view(&self, t: &Theme, id: &'static str) -> Div {
        div().relative().flex_none().h_0().child(
            self.drawn(t, Some(t.border), id)
                .absolute()
                .bottom_0()
                .left_0()
                .right_0(),
        )
    }

    /// The bar alone, over a line drawn by what holds it (the Inbox zero horizon).
    pub fn bar_only(&self, t: &Theme, id: &'static str) -> Div {
        self.drawn(t, None, id)
    }

    fn drawn(&self, t: &Theme, strip: Option<Hsla>, id: &'static str) -> Div {
        let line = div().relative().flex_none().h(dp(2.)).overflow_hidden();
        let Some(shown) = self.shown else {
            return line;
        };
        let until = self.until;
        let border = strip.unwrap_or(gpui::transparent_black());
        // Fading in from its tail: the primary colours, or in Mono, whose primary is dark
        // grey, the text colour, so it shows in dark mode as in light (`bar_fill`).
        let (from, to) = if crate::theme::colors() == crate::theme::Colors::Mono {
            (t.text.opacity(0.), t.text)
        } else {
            let (from, to) = crate::theme::primary();
            (c(from, 0.), c(to, 1.))
        };
        line.child(div().absolute().inset_0().with_animation(
            id,
            // Only asks for a frame each time: where the bar is and how much the strip
            // shows come from the clock. Each frame draws the whole window, so no more
            // than 60 a second, smooth still on a 120 Hz display.
            gpui::Animation::new(PASS).repeat().with_max_fps(60.),
            move |line, _| {
                let now = std::time::Instant::now();
                line.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(border)
                        .opacity(Self::strip_opacity(shown, until, now)),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .h_full()
                        .w(gpui::relative(BAR))
                        .rounded_full()
                        .bg(gradient(90., from, to))
                        .left(gpui::relative(Self::bar_left(shown, now))),
                )
            },
        ))
    }
}

/// A soft box in `tone` with an alert icon, the message and `after` under it on the right
/// (a button): the error callout's look, still, for a warning that stays (an alias's mail
/// that may be treated as spam, in amber).
pub fn callout(
    t: &crate::theme::Theme,
    tone: gpui::Hsla,
    message: impl Into<SharedString>,
    after: Option<gpui::AnyElement>,
) -> gpui::Div {
    div()
        // Read left to right wherever it sits, also in a centered column.
        .text_left()
        .flex()
        .items_start()
        .gap(dp(10.))
        .px(dp(12.))
        .py(dp(10.))
        .rounded(dp(10.))
        .bg(tone.opacity(0.1))
        .border_1()
        .border_color(tone.opacity(0.3))
        .child(div().pt(dp(1.)).child(icon("alert", 15., tone)))
        .child(
            div()
                .flex_1()
                .min_w(dp(0.))
                .flex()
                .flex_col()
                .gap(dp(8.))
                .child(
                    div()
                        .text_size(dp(12.5))
                        .line_height(dp(18.))
                        // Read from the left, even in a centred place (the welcome screen).
                        .text_left()
                        .text_color(t.text)
                        .child(sentence(message.into())),
                )
                .children(after.map(|after| div().flex().justify_end().child(after))),
        )
}

/// `text` starting with a capital, as a sentence does: an error's own words start lowercase
/// ("saving the sign-in to the system keychain: …"). Text that already does, or a script
/// without capitals, is left as it is.
pub fn sentence(text: SharedString) -> SharedString {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_lowercase() => {
            first.to_uppercase().chain(chars).collect::<String>().into()
        }
        _ => text,
    }
}

/// What went wrong, in a soft rose box with an alert icon (the Add account sheet, Settings ›
/// Privacy & Security › Contacts). It opens over a moment (its height and opacity) so what
/// holds it grows smoothly instead of jumping. `after`, if any, sits under the message on
/// the right (a button).
pub fn error_callout(
    t: &crate::theme::Theme,
    error: &SharedString,
    after: Option<gpui::AnyElement>,
) -> gpui::AnyElement {
    opening_callout(t, t.rose, error, after)
}

/// The error callout in amber: nothing failed, there is a choice to make first (a
/// certificate to use or trust, with its button under the message).
pub fn warning_callout(
    t: &crate::theme::Theme,
    warning: &SharedString,
    after: Option<gpui::AnyElement>,
) -> gpui::AnyElement {
    opening_callout(t, t.amber, warning, after)
}

fn opening_callout(
    t: &crate::theme::Theme,
    tone: gpui::Hsla,
    error: &SharedString,
    after: Option<gpui::AnyElement>,
) -> gpui::AnyElement {
    let callout = callout(t, tone, error.clone(), after);
    if crate::system::reduces_motion() {
        return callout.into_any_element();
    }
    // Each new message opens again (keyed by its text).
    let key = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        error.hash(&mut hasher);
        hasher.finish() as usize
    };
    div()
        .overflow_hidden()
        .child(callout)
        .with_animation(
            ("error-callout", key),
            gpui::Animation::new(std::time::Duration::from_millis(280))
                .with_easing(gpui::ease_out_quint()),
            // Grows to 240 while it opens, then has no cap at all, so a long message (a
            // certificate's fingerprint, a button under it) is never cut once open.
            |d, delta| {
                if delta < 1. {
                    d.max_h(dp(240. * delta)).opacity(delta)
                } else {
                    d
                }
            },
        )
        .into_any_element()
}

#[cfg(test)]
mod loading_line_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_load_over_at_once_never_shows_its_line() {
        let mut line = LoadingLine::default();
        // Loading, not shown yet: a frame is wanted for it to show later.
        assert!(line.update(true));
        assert!(line.shown.is_none());
        assert!(!line.update(false));
        assert!(line.shown.is_none() && line.until.is_none());
    }

    #[test]
    fn a_line_that_showed_stays_a_moment_then_ends_with_its_pass() {
        let mut line = LoadingLine {
            since: Some(Instant::now() - SHOW_AFTER),
            ..Default::default()
        };
        assert!(!line.update(true));
        assert!(line.shown.is_some());
        // Done at once: it stays its moment.
        assert!(line.update(false));
        assert!(line.until.is_none());
        // Past its moment: it stays until the pass it is on is over, not a moment less.
        let start = Instant::now() - SHOWN_FOR;
        line.shown = Some(start);
        line.update(false);
        let until = line.until.expect("ending");
        assert!(line.shown.is_some());
        assert_eq!(until, start + PASS);
        // Once the pass is over, the line goes.
        line.until = Some(Instant::now() - Duration::from_millis(1));
        line.update(false);
        assert!(line.shown.is_none() && line.until.is_none());
    }

    #[test]
    fn the_line_ends_only_when_the_bar_is_past_the_right_edge() {
        let origin = Instant::now();
        for ms in [0u64, 300, 700, 1399, 1400, 2100, 5000] {
            let now = origin + Duration::from_millis(ms);
            let end = LoadingLine::pass_end(origin, now);
            assert!(end > now, "ends before {ms}ms");
            assert!(end - now <= PASS);
            // Just before the end the bar is wholly past the right edge.
            assert!(LoadingLine::bar_left(origin, end - Duration::from_millis(1)) >= 1.);
        }
    }

    #[test]
    fn the_bar_crosses_the_whole_line_one_way_before_it_starts_again() {
        let origin = Instant::now();
        let at = |ms: u64| LoadingLine::bar_left(origin, origin + Duration::from_millis(ms));
        let pass = PASS.as_millis() as u64;
        // A pass starts with the bar wholly off the left edge ...
        assert!(at(0) + BAR <= 0.);
        // ... only ever moves right ...
        let mut last = at(0);
        for ms in (10..pass).step_by(10) {
            let left = at(ms);
            assert!(left >= last, "went back at {ms}ms");
            last = left;
        }
        // ... and has wholly left the right edge before the next one starts.
        assert!(at(pass - 1) >= 1.);
        assert!(at(pass) + BAR <= 0.);
    }

    #[test]
    fn a_load_back_before_the_line_ends_keeps_the_bar_going() {
        let start = Instant::now() - SHOWN_FOR;
        let mut line = LoadingLine {
            shown: Some(start),
            ..Default::default()
        };
        line.update(false);
        assert!(line.until.is_some());
        line.update(true);
        assert!(line.until.is_none());
        assert_eq!(line.shown, Some(start));
    }
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    fn screen(width: f32, height: f32) -> Option<gpui::Size<Pixels>> {
        Some(gpui::size(px(width), px(height)))
    }

    #[test]
    fn larger_sizes_are_offered_only_where_the_window_fits() {
        // A 13-inch MacBook Air, clear of the menu bar and the Dock.
        assert_eq!(sizes_that_fit(screen(1470., 890.)), [90, 100, 110]);
        assert_eq!(sizes_that_fit(screen(1470., 920.)), [90, 100, 110, 125]);
        // A 1440p screen, and a 4K one at 1.5.
        assert_eq!(
            sizes_that_fit(screen(2560., 1360.)),
            [90, 100, 110, 125, 150, 175]
        );
        assert_eq!(
            sizes_that_fit(screen(2560., 1200.)),
            [90, 100, 110, 125, 150]
        );
        // 100% and smaller stay, even where nothing fits.
        assert_eq!(sizes_that_fit(screen(800., 600.)), [90, 100]);
        // Not known: all of them.
        assert_eq!(
            sizes_that_fit(None).len(),
            crate::settings::ZOOM_STEPS.len()
        );
    }

    #[test]
    fn a_size_that_does_not_fit_draws_at_the_largest_below_it() {
        let small = screen(1470., 890.);
        assert_eq!(zoom_that_fits(1.75, small), 1.1);
        assert_eq!(zoom_that_fits(1.75, screen(2560., 1200.)), 1.5);
        assert_eq!(zoom_that_fits(1.75, screen(2560., 1360.)), 1.75);
        // What fits, or is smaller, is drawn as picked.
        assert_eq!(zoom_that_fits(1.1, small), 1.1);
        assert_eq!(zoom_that_fits(0.9, small), 0.9);
        assert_eq!(zoom_that_fits(1., screen(800., 600.)), 1.);
    }
}

#[cfg(test)]
mod callout_tests {
    use super::sentence;

    #[test]
    fn a_callout_message_reads_as_a_sentence() {
        assert_eq!(
            sentence("saving the sign-in: Attribute too long".into()).as_ref(),
            "Saving the sign-in: Attribute too long"
        );
        assert_eq!(sentence("Already one".into()).as_ref(), "Already one");
        assert_eq!(sentence("ébauche".into()).as_ref(), "Ébauche");
        assert_eq!(sentence("「日本」".into()).as_ref(), "「日本」");
        assert_eq!(sentence("".into()).as_ref(), "");
    }
}

/// Three dots that rise and brighten in turn: the sign that writing help is at work,
/// wherever it is (the reader's card, the composer's, Settings). Still, when the system
/// asks for less motion.
pub fn ai_dots(color: gpui::Hsla) -> gpui::AnyElement {
    let still = crate::system::reduces_motion();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(dp(3.))
        .h(dp(14.))
        .children((0..3usize).map(move |i| {
            let dot = div().size(dp(5.)).rounded_full().bg(color);
            if still {
                return dot.opacity(0.7).into_any_element();
            }
            dot.with_animation(
                ("ai-dot", i),
                gpui::Animation::new(std::time::Duration::from_millis(1200)).repeat(),
                move |dot, delta| {
                    // Each dot a sixth of a cycle after the one before: up and back once.
                    let phase = (delta - i as f32 / 6.).rem_euclid(1.);
                    let level = if phase < 0.5 {
                        (phase * std::f32::consts::TAU).sin()
                    } else {
                        0.
                    };
                    dot.opacity(0.35 + 0.65 * level).mt(dp(-3. * level))
                },
            )
            .into_any_element()
        }))
        .into_any_element()
}

/// Writing help at work: its dots, in the accent it answers in, and `label` ("Thinking…")
/// beside them, as the place shows its text.
pub fn ai_working(t: &crate::theme::Theme, label: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(dp(8.))
        .child(ai_dots(t.mint))
        .child(label)
}
