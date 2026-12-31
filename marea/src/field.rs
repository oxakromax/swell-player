//! One line to type in. GPUI has the keyboard and the input methods, but no text field.

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, GlobalElementId, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Role, ShapedLine, SharedString,
    Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, point,
    prelude::*, px, relative, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// No name of anything is this long.
const LONGEST: usize = 200;
/// An address can be.
const LONGEST_ADDRESS: usize = 8000;

pub enum Typed {
    Changed,
    /// Enter.
    Done,
    /// Escape.
    Leave,
}

pub struct Field {
    pub focus: FocusHandle,
    hint: SharedString,
    longest: usize,
    text: String,
    /// What is selected; empty, it is the caret.
    selected: Range<usize>,
    /// The caret is at the start of what is selected.
    backwards: bool,
    /// What an input method is still composing.
    marked: Option<Range<usize>>,
    line: Option<ShapedLine>,
    /// Where the text starts, which is out of sight when it is longer than the field.
    start: Point<Pixels>,
}

impl EventEmitter<Typed> for Field {}

impl Field {
    pub fn new(hint: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            hint: hint.into(),
            longest: LONGEST,
            text: String::new(),
            selected: 0..0,
            backwards: false,
            marked: None,
            line: None,
            start: Point::default(),
        }
    }

    /// To write a whole address in.
    pub fn for_address(mut self) -> Self {
        self.longest = LONGEST_ADDRESS;
        self
    }

    pub fn hint(&mut self, hint: &'static str) {
        self.hint = hint.into();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_owned();
        self.selected = text.len()..text.len();
        self.marked = None;
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.backwards = false;
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.backwards {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    /// Puts the caret somewhere, leaving behind a selection if `selecting`.
    fn go(&mut self, to: usize, selecting: bool, cx: &mut Context<Self>) {
        let anchor = match (selecting, self.backwards) {
            (false, _) => to,
            (true, true) => self.selected.end,
            (true, false) => self.selected.start,
        };
        self.backwards = to < anchor;
        self.selected = to.min(anchor)..to.max(anchor);
        cx.notify();
    }

    /// The letter or word that ends before the caret.
    fn before(&self, word: bool) -> usize {
        let text = &self.text[..self.caret()];
        if word {
            text.unicode_word_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        } else {
            text.grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i)
        }
    }

    fn after(&self, word: bool) -> usize {
        let at = self.caret();
        let text = &self.text[at..];
        let next = if word {
            text.unicode_word_indices().next()
        } else {
            text.grapheme_indices(true).next()
        };
        next.map_or(self.text.len(), |(i, part)| at + i + part.len())
    }

    fn put(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        let new: String = new
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if self.text.len() - range.len() + new.len() > self.longest {
            return;
        }
        self.text.replace_range(range.clone(), &new);
        let end = range.start + new.len();
        self.selected = end..end;
        self.backwards = false;
        self.marked = None;
        cx.emit(Typed::Changed);
        cx.notify();
    }

    fn erase(&mut self, to: usize, cx: &mut Context<Self>) {
        let range = if self.selected.is_empty() {
            to.min(self.caret())..to.max(self.caret())
        } else {
            self.selected.clone()
        };
        if !range.is_empty() {
            self.put(range, "", cx);
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let text = self.text[self.selected.clone()].to_owned();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Letters are not here: they come from the input method, once nobody takes the key.
    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (key, mods) = (&event.keystroke.key, &event.keystroke.modifiers);
        let (whole, more) = (mods.secondary(cx), mods.shift);
        match key.as_str() {
            "backspace" => self.erase(self.before(whole), cx),
            "delete" => self.erase(self.after(whole), cx),
            "left" if !more && !whole && !self.selected.is_empty() => {
                self.go(self.selected.start, false, cx)
            }
            "right" if !more && !whole && !self.selected.is_empty() => {
                self.go(self.selected.end, false, cx)
            }
            "left" => self.go(self.before(whole), more, cx),
            "right" => self.go(self.after(whole), more, cx),
            "home" => self.go(0, more, cx),
            "end" => self.go(self.text.len(), more, cx),
            "enter" => cx.emit(Typed::Done),
            "escape" => cx.emit(Typed::Leave),
            "a" if whole => self.select_all(cx),
            "c" if whole => self.copy(cx),
            "x" if whole => {
                self.copy(cx);
                self.erase(self.caret(), cx);
            }
            "v" if whole => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.put(self.selected.clone(), text.trim(), cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn under(&self, x: Pixels) -> usize {
        match &self.line {
            Some(line) if !self.text.is_empty() => line.closest_index_for_x(x - self.start.x),
            _ => 0,
        }
    }

    // Input methods count in UTF-16.

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let count = |to: usize| self.text[..to].encode_utf16().count();
        count(range.start)..count(range.end)
    }

    fn bytes(&self, range: &Range<usize>) -> Range<usize> {
        from_utf16(&self.text, range)
    }
}

fn from_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    let find = |to: usize| {
        let mut passed = 0;
        text.char_indices()
            .find(|(_, c)| {
                let here = passed >= to;
                passed += c.len_utf16();
                here
            })
            .map_or(text.len(), |(i, _)| i)
    };
    let start = find(range.start);
    start..find(range.end).max(start)
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.bytes(&range);
        actual.replace(self.to_utf16(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(&self.selected),
            reversed: self.backwards,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.put(range, new, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let from = range.start;
        let before = self.text.len() - range.len();
        self.put(range, new, cx);
        let length = self.text.len().saturating_sub(before);
        self.marked = (length > 0).then_some(from..from + length);
        if let (Some(selected), Some(marked)) = (selected, &self.marked) {
            let within = from_utf16(&self.text[marked.clone()], &selected);
            self.selected = from + within.start..from + within.end;
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.bytes(&range);
        let line = self.line.as_ref().filter(|line| line.text == self.text)?;
        let x = |i| self.start.x + line.x_for_index(i);
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let i = self.under(at.x);
        Some(self.to_utf16(&(0..i)).end)
    }
}

/// The text itself, with its caret.
struct Line(Entity<Field>);

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Option<ShapedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<ShapedLine> {
        let field = self.0.read(cx);
        let style = window.text_style();
        let run = |len, underline: bool| TextRun {
            len,
            font: style.font(),
            color: if field.text.is_empty() {
                style.color.opacity(0.55)
            } else {
                style.color
            },
            background_color: None,
            underline: underline.then(|| UnderlineStyle {
                color: Some(style.color),
                thickness: px(1.0),
                wavy: false,
            }),
            strikethrough: None,
        };
        let (text, runs) = if field.text.is_empty() {
            (field.hint.clone(), vec![run(field.hint.len(), false)])
        } else {
            let marked = field.marked.clone().unwrap_or(0..0);
            let runs = vec![
                run(marked.start, false),
                run(marked.len(), true),
                run(field.text.len() - marked.end, false),
            ];
            (field.text.clone().into(), runs)
        };
        let runs: Vec<_> = runs.into_iter().filter(|run| run.len > 0).collect();
        let size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text, size, &runs, None);
        // The caret is always in sight.
        let caret = if field.text.is_empty() {
            px(0.0)
        } else {
            line.x_for_index(field.caret())
        };
        let hidden = (caret + px(3.0) - bounds.size.width).max(px(0.0));
        let start = point(bounds.left() - hidden, bounds.top());
        self.0.update(cx, |field, _| field.start = start);
        Some(line)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        line: &mut Option<ShapedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(line) = line.take() else { return };
        let field = self.0.read(cx);
        let (focus, start) = (field.focus.clone(), field.start);
        let empty = field.text.is_empty();
        let (selected, caret) = (field.selected.clone(), field.caret());
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let ink = window.text_style().color;
        let x = |i| start.x + if empty { px(0.0) } else { line.x_for_index(i) };
        if !selected.is_empty() {
            let (from, to) = (x(selected.start), x(selected.end));
            let across = size(to - from, bounds.size.height);
            window.paint_quad(fill(
                Bounds::new(point(from, bounds.top()), across),
                ink.opacity(0.2),
            ));
        }
        let _ = line.paint(
            start,
            window.line_height(),
            TextAlign::Left,
            None,
            window,
            cx,
        );
        if focus.is_focused(window) {
            let caret = Bounds::new(
                point(x(caret), bounds.top()),
                size(px(2.5), bounds.size.height),
            );
            window.paint_quad(fill(caret, ink));
        }
        self.0.update(cx, |field, _| field.line = Some(line));
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("field")
            .role(Role::TextInput)
            .aria_label(self.hint.clone())
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    let to = this.under(e.position.x);
                    match e.click_count {
                        1 => this.go(to, e.modifiers.shift, cx),
                        _ => this.select_all(cx),
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                if e.pressed_button == Some(MouseButton::Left) && this.focus.is_focused(window) {
                    this.go(this.under(e.position.x), true, cx);
                }
            }))
            .w_full()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(Line(cx.entity()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_methods_count_in_utf16() {
        // "é" is two bytes and one unit; the note is four bytes and two units.
        let text = "é🎵a";
        assert_eq!(from_utf16(text, &(0..1)), 0..2);
        assert_eq!(from_utf16(text, &(1..3)), 2..6);
        assert_eq!(from_utf16(text, &(3..4)), 6..7);
        assert_eq!(from_utf16(text, &(9..12)), 7..7);
    }
}
