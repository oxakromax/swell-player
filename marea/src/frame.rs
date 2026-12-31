//! The window's own bar: it has no strip of its own, only the top of the sky, where the window
//! is moved from and its buttons are.
//!
//! macOS keeps its three buttons and draws them there itself. On Linux the desktop may insist on
//! its own bar (or lack what this needs); then nothing of this is drawn.

use gpui::{
    AnyElement, App, Context, CursorStyle, Decorations, DispatchPhase, Hsla, MouseButton,
    MouseDownEvent, MouseMoveEvent, ResizeEdge, Tiling, WeakEntity, Window, WindowButton,
    WindowControlArea, canvas, div, prelude::*, px,
};

use crate::{
    app::Marea,
    draw::Icon,
    house::House,
    i18n::tr,
    views::{at, icon_button},
};

/// How much of the top belongs to the window. The header begins under it.
pub const TOP: f32 = 30.0;
/// The header's own height, whose empty parts move the window too.
const HEADER: f32 = 84.0;
const BUTTON: f32 = 28.0;
/// How near an edge resizes the window, and how near a corner two edges.
const EDGE: f32 = 5.0;
const CORNER: f32 = 14.0;

const MAC: bool = cfg!(target_os = "macos");
/// Windows moves, resizes and closes the window itself once it knows what is where.
const WINDOWS: bool = cfg!(windows);

/// Which edges touch something else, if the window's bar is ours to draw.
fn ours(window: &Window) -> Option<Tiling> {
    if MAC || WINDOWS {
        return Some(Tiling::tiled()); // The system sees to the edges.
    }
    match window.window_decorations() {
        Decorations::Client { tiling } => Some(tiling),
        Decorations::Server => None,
    }
}

impl Marea {
    /// Moves the window. A press alone does not: a second one enlarges it.
    fn grip(&self, from: f32, to: f32, cx: &mut Context<Self>) -> gpui::Div {
        let grip = at(0.0, from).w_full().h(px(to - from));
        if WINDOWS {
            return grip.child(
                div()
                    .size_full()
                    .window_control_area(WindowControlArea::Drag),
            );
        }
        grip.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &MouseDownEvent, window, cx| {
                this.gripped = e.click_count == 1;
                cx.notify();
                if e.click_count == 2 {
                    if MAC {
                        window.titlebar_double_click();
                    } else {
                        window.zoom_window();
                    }
                }
            }),
        )
        .when(!MAC, |grip| {
            grip.on_mouse_down(MouseButton::Right, |e, window, _| {
                if window.window_controls().window_menu {
                    window.show_window_menu(e.position);
                }
            })
        })
    }

    /// The empty parts of the header. What can be pressed there goes over it.
    pub fn header_grip(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        ours(window)?;
        Some(self.grip(TOP, HEADER, cx).into_any_element())
    }

    /// What goes over everything: the window can always be moved, resized and closed.
    pub fn frame(&self, ink: Hsla, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(tiling) = ours(window) else {
            return Vec::new();
        };
        let mut frame = vec![self.grip(0.0, TOP, cx).occlude().into_any_element()];
        if self.gripped {
            frame.push(pull(cx.weak_entity()));
        }
        if !MAC {
            use WindowButton::{Close, Maximize, Minimize};
            let (left, right) = match cx.button_layout() {
                Some(layout) => (layout.left.to_vec(), layout.right.to_vec()),
                None => (vec![], vec![Some(Minimize), Some(Maximize), Some(Close)]),
            };
            for (buttons, on_left) in [(left, true), (right, false)] {
                let side = at(0.0, 1.0).flex().gap_1();
                let side = if on_left {
                    side.left(px(6.0))
                } else {
                    side.left_auto().right(px(6.0))
                };
                let buttons = buttons
                    .into_iter()
                    .flatten()
                    .filter_map(|b| button(b, ink, window));
                frame.push(side.children(buttons).into_any_element());
            }
        }
        if !window.is_maximized() && !window.is_fullscreen() {
            frame.extend(edges(ink, tiling));
        }
        frame
    }
}

/// Waits for the hand that holds the bar to move, wherever it goes: a quick one is outside the
/// bar, or the window, at once.
fn pull(marea: WeakEntity<Marea>) -> AnyElement {
    let listen = move |_, _, window: &mut Window, _: &mut App| {
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            let held = |this: &mut Marea, _: &mut Context<Marea>| std::mem::take(&mut this.gripped);
            if phase == DispatchPhase::Capture
                && marea.update(cx, held).unwrap_or_default()
                && e.pressed_button == Some(MouseButton::Left)
            {
                window.start_window_move();
            }
        });
    };
    canvas(|_, _, _| (), listen).absolute().into_any_element()
}

fn button(which: WindowButton, ink: Hsla, window: &Window) -> Option<AnyElement> {
    let can = window.window_controls();
    let (name, icon, area) = match which {
        WindowButton::Minimize if can.minimize => {
            (tr("Minimize"), Icon::Minimize, WindowControlArea::Min)
        }
        WindowButton::Maximize if can.maximize => {
            let large = window.is_maximized();
            let name = if large { tr("Restore") } else { tr("Maximize") };
            (name, Icon::Maximize(large), WindowControlArea::Max)
        }
        WindowButton::Close => (tr("Close"), Icon::Cross, WindowControlArea::Close),
        _ => return None,
    };
    let act = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| match which {
        WindowButton::Minimize => window.minimize_window(),
        WindowButton::Maximize => window.zoom_window(),
        WindowButton::Close => House::close(window, cx),
    };
    let button = icon_button(name, icon, BUTTON, ink)
        // What is under it would move the window.
        .occlude()
        .when(!window.is_window_active(), |b| b.opacity(0.6))
        .window_control_area(area);
    Some(if WINDOWS {
        button.into_any_element()
    } else {
        button.on_click(act).into_any_element()
    })
}

/// A thin line around the window, and where it is resized from.
fn edges(ink: Hsla, tiling: Tiling) -> Vec<AnyElement> {
    let free = [!tiling.top, !tiling.right, !tiling.bottom, !tiling.left];
    if !free.contains(&true) {
        return Vec::new();
    }
    let [top, right, bottom, left] = free;
    let line = div()
        .absolute()
        .size_full()
        .border_color(ink.opacity(0.25))
        .when(top, |l| l.border_t_1())
        .when(right, |l| l.border_r_1())
        .when(bottom, |l| l.border_b_1())
        .when(left, |l| l.border_l_1());
    let grip = |edge: ResizeEdge, cursor: CursorStyle| {
        div().absolute().occlude().cursor(cursor).on_mouse_down(
            MouseButton::Left,
            move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(edge);
            },
        )
    };
    let (edge, corner) = (px(EDGE), px(CORNER));
    let sides = [
        (top, ResizeEdge::Top, CursorStyle::ResizeUpDown),
        (bottom, ResizeEdge::Bottom, CursorStyle::ResizeUpDown),
        (left, ResizeEdge::Left, CursorStyle::ResizeLeftRight),
        (right, ResizeEdge::Right, CursorStyle::ResizeLeftRight),
        (
            top && left,
            ResizeEdge::TopLeft,
            CursorStyle::ResizeUpLeftDownRight,
        ),
        (
            bottom && right,
            ResizeEdge::BottomRight,
            CursorStyle::ResizeUpLeftDownRight,
        ),
        (
            top && right,
            ResizeEdge::TopRight,
            CursorStyle::ResizeUpRightDownLeft,
        ),
        (
            bottom && left,
            ResizeEdge::BottomLeft,
            CursorStyle::ResizeUpRightDownLeft,
        ),
    ];
    let mut all = vec![line.into_any_element()];
    all.extend(
        sides
            .into_iter()
            .filter(|(free, ..)| *free)
            .map(|(_, which, cursor)| {
                let grip = grip(which, cursor);
                match which {
                    ResizeEdge::Top => grip.top_0().left_0().w_full().h(edge),
                    ResizeEdge::Bottom => grip.bottom_0().left_0().w_full().h(edge),
                    ResizeEdge::Left => grip.top_0().left_0().h_full().w(edge),
                    ResizeEdge::Right => grip.top_0().right_0().h_full().w(edge),
                    ResizeEdge::TopLeft => grip.top_0().left_0().size(corner),
                    ResizeEdge::BottomRight => grip.bottom_0().right_0().size(corner),
                    ResizeEdge::TopRight => grip.top_0().right_0().size(corner),
                    ResizeEdge::BottomLeft => grip.bottom_0().left_0().size(corner),
                }
                .into_any_element()
            }),
    );
    all
}
