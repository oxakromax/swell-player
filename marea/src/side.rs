//! The menu beside the list: every page one goes back to, a press away. Where it has no room
//! of its own it opens over the window.

use gpui::{
    AnyElement, Context, MouseButton, MouseDownEvent, Role, SharedString, UniformListScrollHandle,
    WeakEntity, Window, canvas, div, prelude::*, px, uniform_list,
};
use std::{ops::Range, rc::Rc};

use crate::{
    app::{Marea, Mode},
    draw::{self, Icon},
    i18n::tr,
    library::Item,
    lists::{Door, List},
    menu::{Ask, Subject},
    player::Swell,
    sea::BAND,
    songs::{Carried, icon_of},
    views::{DISPLAY, MENU, SIDE, Shown, at, cover_side, icon_button, press, roomy},
};

const LINE: f32 = 33.0;

#[derive(Clone, PartialEq)]
pub enum Line {
    /// The name of the lines under it, and whether playlists can be made there.
    Heading(&'static str, bool),
    Door(Door),
}

/// The pages in the menu.
pub fn lines(swell: &Swell) -> Vec<Line> {
    let ready = swell.library.is_loaded();
    let loved = swell
        .library
        .favorite_count(|i: &Item| matches!(i, Item::Track(_)));
    let songs = Door {
        more: if ready { loved.to_string() } else { "".into() }.into(),
        ..Door::new(List::Favourites, tr("Tracks"))
    };
    let door = Line::Door;
    let mut all = vec![
        door(Door::home()),
        door(Door::explore()),
        door(Door::search()),
        Line::Heading(tr("Collection"), false),
        door(songs),
        door(Door::albums()),
        door(Door::artists()),
        door(Door::mixes()),
        door(Door::history()),
        Line::Heading(tr("Playlists"), ready),
    ];
    all.extend(swell.library.playlists().iter().map(|p| {
        door(Door {
            more: "".into(),
            ..p.into()
        })
    }));
    all
}

/// What the menu shows besides the window's colours.
#[derive(Clone, Default, PartialEq)]
pub struct Places {
    pub lines: Vec<Line>,
    /// The page that is open, if the list is.
    pub here: Option<List>,
    /// Where what plays comes from.
    pub playing: Option<List>,
    /// It is over the window instead of beside the list.
    pub over: bool,
}

pub struct Side {
    pub shown: Shown,
    pub places: Places,
    pub swell: Option<Rc<Swell>>,
    pub marea: WeakEntity<Marea>,
    scroll: UniformListScrollHandle,
}

impl Side {
    pub fn new(shown: Shown, marea: WeakEntity<Marea>) -> Self {
        Self {
            shown,
            places: Places::default(),
            swell: None,
            marea,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn line(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let text = self.shown.inks.text.color();
        let door = match self.places.lines.get(i) {
            None => return div().into_any_element(),
            Some(Line::Heading(name, makes)) => {
                return div()
                    .w_full()
                    .h(px(LINE))
                    .pl_3()
                    .pr_1()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .font_family(DISPLAY)
                            .text_size(px(14.0))
                            .line_height(px(28.0))
                            .child(*name),
                    )
                    .when(*makes, |line| {
                        let new = icon_button(tr("New Playlist…"), Icon::Plus, 30.0, text);
                        line.child(new.on_click(press(&self.marea, |m, window, cx| {
                            m.ask_for(Ask::NewPlaylist, window, cx)
                        })))
                    })
                    .into_any_element();
            }
            Some(Line::Door(door)) => door.clone(),
        };
        let here = self.places.here.as_ref() == Some(&door.to);
        let playing = self.places.playing.as_ref() == Some(&door.to);
        let icon = match &door.to {
            List::Search => Some(Icon::Search),
            to => icon_of(to),
        };
        // A song can be dropped on a playlist of the user's.
        let own = match (&door.to, &self.swell) {
            (List::Playlist(id), Some(swell)) => {
                swell.library.own_playlists().iter().any(|p| p.uuid == *id)
            }
            _ => false,
        };
        let (to, menu, into) = (door.clone(), door.clone(), door.clone());
        let (marea, swell) = (self.marea.clone(), self.swell.clone());
        let picture = |icon: Icon, size: f32| {
            canvas(
                |_, _, _| {},
                move |b, _, window, _| draw::paint_icon(icon, b, text, window),
            )
            .size(px(size))
            .flex_none()
        };
        div()
            .id(i)
            .role(Role::Button)
            .aria_label(door.title.clone())
            .w_full()
            .h(px(LINE))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded_full()
            .cursor_pointer()
            .text_size(px(15.0))
            .line_height(px(22.0))
            .when(here, |l| l.bg(text.opacity(0.14)))
            .hover(|l| l.bg(text.opacity(if here { 0.18 } else { 0.08 })))
            .on_click(press(&self.marea, move |m, window, cx| {
                m.open(to.clone(), window, cx)
            }))
            .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, window, cx| {
                let subject = (swell.as_ref())
                    .filter(|_| menu.to.link().is_some())
                    .map(|swell| Subject::door(&menu, swell));
                if let Some(subject) = subject {
                    let ask = Ask::Menu(Box::new(subject), e.position);
                    // After the press, or it would take the keyboard from the menu.
                    let marea = marea.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = marea.update(cx, |m, cx| m.ask_for(ask, window, cx));
                    });
                }
            })
            .when(own, |l| {
                l.drag_over::<Carried>(move |l, _, _, _| l.bg(text.opacity(0.3)))
                    .on_drop(cx.listener(move |this, carried: &Carried, _, cx| {
                        let (Some(swell), List::Playlist(id)) = (this.swell.clone(), &into.to)
                        else {
                            return;
                        };
                        let (id, title) = (id.clone(), into.title.to_string());
                        let song = carried.song.id;
                        cx.spawn(async move |_, _| {
                            swell.add_to_playlist(id, title, vec![song]).await;
                        })
                        .detach();
                    }))
            })
            .children(icon.map(|icon| picture(icon, 17.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(here, |t| t.font_weight(gpui::FontWeight::BOLD))
                    .child(door.title.clone()),
            )
            .when(playing, |l| l.child(picture(Icon::Volume(true), 15.0)))
            .when(!door.more.is_empty(), |l| {
                l.child(
                    div()
                        .flex_none()
                        .text_size(px(13.0))
                        .opacity(0.8)
                        .child(door.more.clone()),
                )
            })
            .into_any_element()
    }
}

impl Render for Side {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Shown {
            w,
            h,
            presence,
            inks,
            ..
        } = self.shown.clone();
        let over = self.places.over;
        let rows = cx.processor(|this: &mut Self, rows: Range<usize>, _, cx| {
            rows.map(|i| this.line(i, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("places", self.places.lines.len(), rows)
            .track_scroll(&self.scroll)
            .size_full();
        let beside = self.marea.clone();
        let cover = cover_side(h);
        let list_bottom = BAND
            + 92.0
            + if over || cover == 0.0 {
                0.0
            } else {
                cover + 26.0
            };
        let name: SharedString = tr("Sidebar").into();
        div()
            .size_full()
            .text_color(inks.text.color())
            .opacity(presence)
            .when(over, |all| {
                // A press beside it closes it.
                all.occlude()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = beside.update(cx, |m, cx| m.close_side(cx));
                    })
            })
            .child(
                at(if over { 16.0 } else { SIDE - 12.0 }, 84.0)
                    .id("side")
                    .role(Role::Navigation)
                    .aria_label(name)
                    .w(px((MENU + if over { 40.0 } else { 0.0 }).min(w - 32.0)))
                    .bottom(px(list_bottom))
                    .when(over, |card| {
                        card.p_3()
                            .rounded_lg()
                            .shadow_lg()
                            .bg(inks.sky.color())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    })
                    .child(list),
            )
            // The cover leads to the song it is of.
            .when(!over && roomy(w) && cover > 0.0 && presence > 0.0, |all| {
                all.child(
                    at(SIDE, h - BAND - 104.0 - cover)
                        .id("cover")
                        .size(px(cover))
                        .role(Role::Button)
                        .aria_label(tr("Show Now Playing"))
                        .tooltip(crate::views::tip(tr("Show Now Playing"), inks.text.color()))
                        .cursor_pointer()
                        .on_click(press(&self.marea, |m, window, cx| {
                            m.show(Mode::Playing, window, cx)
                        })),
                )
            })
    }
}
