//! The tab list on the left: its rows, how they move, and dragging one to reorder.
//!
//! Every row has a fixed height, so where it belongs follows from the rows above it. A row
//! that is not there yet is drawn shifted, and eases into place. The highlight behind the
//! current tab is one shape that slides between rows.

use std::collections::HashMap;

use iced::advanced::widget::operation::{Operation, Scrollable, scrollable::AbsoluteOffset};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::tooltip::Position;
use iced::widget::{
    Id, Stack, Text, column, container, keyed, mouse_area, row, scrollable, space, text_input,
};
use iced::{Center, Color, Element, Fill, Padding, Rectangle, Shadow, Task, Vector, border};

use crate::actions::Action;
use crate::ui::{self, Ease, Icon, Paint, flat, icon, label};
use crate::{App, Mark, Message, TITLE_BAR, git_colors, git_label};

/// Width of the open sidebar, in logical pixels.
pub const WIDTH: f32 = 200.0;
/// Space between the edges of the sidebar and what is in it.
const MARGIN: f32 = 8.0;
/// Space between two rows.
const GAP: f32 = 2.0;
/// Height of a row, and of one with the branch pill under its label.
const ROW: f32 = 30.0;
const TALL: f32 = 50.0;
/// Room for a label: a row without its paddings, its icon and the button at its end.
const LABEL: f32 = 120.0;
/// How far above its place a new row comes in.
const DROP: f32 = 12.0;
/// The pointer moves this far with the button down before a press is a drag.
const SLOP: f32 = 4.0;
/// Shells count from 1, so no tab has this id. It is the "New tab" row's.
const NEW_TAB: u64 = 0;

/// What the sidebar keeps between frames.
pub struct Sidebar {
    pub open: bool,
    /// How far it has slid in, 0 to 1.
    pub slide: Ease,
    /// The tab under the pointer, so its close button shows. Tabs go by [`crate::layout::Tab::id`].
    pub hover: Option<u64>,
    pub drag: Option<Drag>,
    rows: HashMap<u64, Row>,
    /// Top and height of the highlight behind the current tab.
    chip: (Ease, Ease),
}

/// A row on its way to its place.
struct Row {
    top: Ease,
    fade: Ease,
}

/// A press on a tab, which is a drag once the pointer has moved.
pub struct Drag {
    tab: u64,
    /// Where the pointer and the row's top were at the press.
    from: Option<(f32, f32)>,
    /// The row's top now. `None` until it moves.
    top: Option<f32>,
}

impl Drag {
    pub fn new(tab: u64) -> Self {
        Self {
            tab,
            from: None,
            top: None,
        }
    }

    pub fn moving(&self) -> bool {
        self.top.is_some()
    }
}

impl Sidebar {
    pub fn new() -> Self {
        Self {
            open: true,
            slide: Ease::at(1.0),
            hover: None,
            drag: None,
            rows: HashMap::new(),
            chip: (Ease::at(0.0), Ease::at(ROW)),
        }
    }

    pub fn moving(&self, now: std::time::Instant) -> bool {
        self.slide.moving(now)
            || self.chip.0.moving(now)
            || self.chip.1.moving(now)
            || (self.rows.values()).any(|row| row.top.moving(now) || row.fade.moving(now))
    }
}

/// Where a row that was dragged to `top` belongs: its new place in a list of rows this high.
/// It passes a neighbor once its leading edge is over that one's middle. Its own height is
/// what the neighbor moves by, so it does not flip back, however different the two are.
fn landing(heights: &[f32], from: usize, top: f32) -> usize {
    let middle = |row: usize| {
        let above: f32 = heights[..row].iter().map(|height| height + GAP).sum();
        above + heights[row] / 2.0
    };
    let bottom = top + heights[from];
    let mut to = from;
    while to + 1 < heights.len() && bottom > middle(to + 1) {
        to += 1;
    }
    while to <= from && to > 0 && top < middle(to - 1) {
        to -= 1;
    }
    to
}

/// Scrolls the tab list as little as it takes to show what is from `top` to `bottom` in it.
struct Reveal {
    top: f32,
    bottom: f32,
}

impl Operation<Message> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id != Some(&Id::new("tabs")) {
            return;
        }
        let y = if self.top < translation.y {
            self.top
        } else if self.bottom > translation.y + bounds.height {
            self.bottom - bounds.height
        } else {
            return;
        };
        state.scroll_to(AbsoluteOffset {
            x: None,
            y: Some(y),
        });
    }
}

impl App {
    fn row_height(&self, index: usize) -> f32 {
        if self.tab_git(index).is_some() {
            TALL
        } else {
            ROW
        }
    }

    /// The listed tabs with the top and the height of their places.
    fn places(&self) -> Vec<(usize, f32, f32)> {
        let mut top = 0.0;
        let mut places = Vec::new();
        for index in self.shown_tabs() {
            let height = self.row_height(index);
            places.push((index, top, height));
            top += height + GAP;
        }
        places
    }

    /// Send the sidebar, its rows and the highlight to where they belong.
    pub fn settle_sidebar(&mut self, motion: bool) {
        let now = self.now;
        let (mut rows, mut end) = (Vec::new(), 0.0);
        for (index, top, height) in self.places() {
            end = top + height + GAP;
            rows.push((self.desk.tabs[index].id, top));
            if index == self.desk.current {
                self.sidebar.chip.0.go(top, motion, now);
                self.sidebar.chip.1.go(height, motion, now);
            }
        }
        rows.push((NEW_TAB, end));

        let bar = &mut self.sidebar;
        bar.slide.go(f32::from(u8::from(bar.open)), motion, now);
        bar.rows.retain(|id, _| rows.iter().any(|row| row.0 == *id));
        for (id, top) in rows {
            let row = bar.rows.entry(id).or_insert_with(|| Row {
                top: Ease::at(top - DROP),
                fade: Ease::at(0.0),
            });
            row.top.go(top, motion, now);
            row.fade.go(1.0, motion, now);
        }
    }

    /// Scroll the list to the current tab.
    pub fn reveal_tab(&self) -> Task<Message> {
        let current = |place: &(usize, f32, f32)| place.0 == self.desk.current;
        match self.places().into_iter().find(current) {
            Some((_, top, height)) => iced::advanced::widget::operate(Reveal {
                top,
                bottom: top + height,
            }),
            None => Task::none(),
        }
    }

    /// The pointer is at `y` in the window, with the button down since a press on a tab.
    // shortcut: a drag does not scroll a list longer than the window; scroll near its ends if
    // people keep that many tabs.
    pub fn drag_tab(&mut self, y: f32) {
        let places = self.places();
        let Some(drag) = &mut self.sidebar.drag else {
            return;
        };
        let tab = drag.tab;
        let id = |place: &(usize, f32, f32)| self.desk.tabs[place.0].id;
        let Some(from) = places.iter().position(|place| id(place) == tab) else {
            return;
        };
        let (pressed, start) = *drag.from.get_or_insert((y, places[from].1));
        if drag.top.is_none() && (y - pressed).abs() < SLOP {
            return;
        }
        let last = places[places.len() - 1];
        let lowest = last.1 + last.2 - places[from].2;
        let top = (start + y - pressed).clamp(0.0, lowest);
        drag.top = Some(top);
        let heights: Vec<f32> = places.iter().map(|place| place.2).collect();
        let to = landing(&heights, from, top);
        self.desk.move_tab(places[from].0, places[to].0);
    }

    /// The button went up: the dragged row eases from where it is to its place.
    pub fn drop_tab(&mut self) {
        if let Some(drag) = self.sidebar.drag.take()
            && let Some(top) = drag.top
        {
            if let Some(row) = self.sidebar.rows.get_mut(&drag.tab) {
                row.top = Ease::at(top);
            }
            self.sidebar.chip.0 = Ease::at(top);
        }
    }

    /// The tabs as a list down the left: a search box under the traffic lights, one row per
    /// tab that matches it, a row that opens a new tab, and the app's own buttons.
    pub fn tab_list(&self, paint: Paint) -> Element<'_, Message> {
        let search = text_input("Search tabs", &self.tab_query)
            .id(Id::new("tab_search"))
            .icon(ui::search_icon(13.0))
            .on_input(Message::TabQuery)
            .on_submit(Message::TabGo)
            .padding([5, 8])
            .size(13)
            .style(ui::field(paint, true));
        let bar = Scrollbar::new().width(4).scroller_width(4);
        let list = scrollable(self.tab_rows(paint))
            .id(Id::new("tabs"))
            .direction(Direction::Vertical(bar))
            .style(ui::scroll_style(paint))
            .height(Fill);
        let tools = [Action::Palette, Action::Shortcuts, Action::OpenConfig]
            .map(|action| ui::tool(action, Position::Top, paint));
        let list = container(column![search, list, row(tools).spacing(4)].spacing(MARGIN))
            .width(WIDTH)
            .height(Fill)
            // The traffic lights sit in the merged title bar above.
            .padding(Padding {
                top: TITLE_BAR + 4.0,
                ..Padding::new(MARGIN)
            })
            .style(ui::fill(paint.bar, 0.0));
        // A click beside the name box keeps the name.
        mouse_area(list).on_press(Message::RenameSubmit).into()
    }

    /// The sign that one pane covers the others of its tab.
    pub fn zoomed(&self, index: usize, color: Color) -> Option<Text<'_>> {
        let zoomed = self.desk.tabs[index].grid.maximized().is_some();
        zoomed.then(|| icon(Icon::Zoom, 12.0, color))
    }

    /// One row per listed tab. Pressing a row selects its tab, dragging it reorders, and a
    /// double-click opens the name box in its place.
    fn tab_rows(&self, paint: Paint) -> Element<'_, Message> {
        let bar = &self.sidebar;
        let lifted = (bar.drag.as_ref()).and_then(|drag| Some((drag.tab, drag.top?)));
        // How far row `id` is from its place at `top`, and its colors.
        let state = |id: u64, top: f32| match bar.rows.get(&id) {
            Some(row) => (
                row.top.get(self.now) - top,
                paint.fade(row.fade.get(self.now)),
            ),
            None => (0.0, paint),
        };
        let (mut rows, mut end) = (Vec::new(), 0.0);
        let (mut chip, mut floating) = (None, None);
        for (index, top, height) in self.places() {
            end = top + height + GAP;
            let id = self.desk.tabs[index].id;
            let (shift, faded) = state(id, top);
            let mut body = self.tab_row(index, faded);
            if let Some((_, top)) = lifted.filter(|(tab, _)| *tab == id) {
                floating = Some(at(top, height, lift(body, paint)));
                // Its place stays, empty, until the row is dropped there.
                body = space().into();
            } else if index == self.desk.current {
                let (top, height) = (&bar.chip.0, &bar.chip.1);
                let shape = container(space()).width(Fill).height(Fill);
                let shape = shape.style(ui::fill(paint.chip, 6.0));
                chip = Some(at(top.get(self.now), height.get(self.now), shape.into()));
            } else if bar.hover == Some(id) {
                body = container(body)
                    .height(Fill)
                    .style(ui::fill(paint.hover, 6.0))
                    .into();
            }
            let area = mouse_area(container(body).width(Fill).height(height))
                .on_press(Message::TabPress(id))
                .on_release(Message::TabDrop)
                .on_double_click(Message::Action(Action::Rename))
                .on_middle_press(Message::CloseTab(id))
                .on_enter(Message::TabHover(id))
                .on_exit(Message::TabLeave(id));
            rows.push((id, shifted(area.into(), shift)));
        }
        if rows.is_empty() {
            let none = container(label("No tabs match", 13.0, paint.quiet)).padding([6, 8]);
            rows.push((u64::MAX, shifted(none.into(), 0.0)));
        } else {
            let (shift, faded) = state(NEW_TAB, end);
            let line = row![
                icon(Icon::Plus, 14.0, faded.quiet),
                label("New tab", 13.0, faded.quiet)
            ];
            let button = flat(
                line.spacing(8).align_y(Center).height(Fill),
                false,
                faded,
                Message::Action(Action::NewTab),
            );
            let button = button.width(Fill).height(ROW).padding([0, 8]);
            rows.push((NEW_TAB, shifted(button.into(), shift)));
        }
        let rows = keyed::Column::with_children(rows).spacing(GAP).width(Fill);
        // The chip is over the rows, not under them: the first child sets the stack's size.
        Stack::with_children([rows.into(), chip.into(), floating.into()]).into()
    }

    /// The row of one tab: its icon, its label or the box that renames it, and at the end the
    /// close button, what happened in it, or its shortcut. The branch pill is under the label.
    fn tab_row(&self, index: usize, paint: Paint) -> Element<'_, Message> {
        let id = self.desk.tabs[index].id;
        let current = index == self.desk.current;
        let dragging = self.sidebar.drag.as_ref().is_some_and(Drag::moving);
        let ink = if current { paint.ink } else { paint.quiet };
        let remote = self.tab_remote(index);
        let kind = if remote { Icon::Server } else { Icon::Prompt };
        let tint = if remote { paint.accent } else { ink };

        let zoomed = self.zoomed(index, paint.quiet);
        let room = LABEL - if zoomed.is_some() { 20.0 } else { 0.0 };
        let renamed = self.renaming.and_then(|id| self.desk.tab_of(id));
        let name: Element<_> = if renamed == Some(index) {
            text_input("Name", &self.rename_text)
                .id(Id::new("rename"))
                .on_input(Message::RenameText)
                .on_submit(Message::RenameSubmit)
                .padding([2, 4])
                .size(13)
                .style(ui::field(paint, true))
                .into()
        } else {
            container(label(ui::fit(self.tab_label(index), 13.0, room), 13.0, ink))
                .width(Fill)
                .clip(true)
                .into()
        };
        let end: Option<Element<_>> = if self.sidebar.hover == Some(id) && !dragging {
            let close = flat(
                icon(Icon::Close, 12.0, paint.quiet),
                false,
                paint,
                Message::CloseTab(id),
            );
            Some(close.padding(4).into())
        } else if let Some(mark) = self.tab_mark(index) {
            let (shape, color) = match mark {
                Mark::Running => (Icon::Dots, paint.quiet),
                Mark::Done => (Icon::Check, paint.good),
                Mark::Failed => (Icon::Warning, paint.bad),
                Mark::Bell => (Icon::Bell, paint.warn),
            };
            Some(container(icon(shape, 14.0, color)).padding([3, 0]).into())
        } else {
            (index < 9).then(|| label(format!("⌘{}", index + 1), 11.0, paint.quiet).into())
        };
        let line = row![icon(kind, 14.0, tint), name, zoomed, end]
            .spacing(8)
            .height(ROW)
            .align_y(Center);

        let pill = self.tab_git(index).map(|git| {
            let (ink, fill) = git_colors(git, &self.look.theme);
            // As faded as the rest of the row.
            let (ink, fill) = (ink.scale_alpha(paint.ink.a), fill.scale_alpha(paint.ink.a));
            let name = ui::fit(git_label(git), 11.0, LABEL);
            let name = row![icon(Icon::Branch, 10.0, ink), label(name, 11.0, ink)];
            let pill = container(name.spacing(4).align_y(Center))
                .padding([1, 6])
                .clip(true)
                .style(ui::fill(fill, 8.0));
            // Under the label, not the icon.
            container(pill).padding(Padding {
                left: 22.0,
                ..Padding::ZERO
            })
        });
        container(column![line].push(pill))
            .padding(Padding {
                left: 8.0,
                right: 6.0,
                ..Padding::ZERO
            })
            .into()
    }
}

/// `content` in a box `height` high, `top` from the top of the list.
fn at<'a>(top: f32, height: f32, content: Element<'a, Message>) -> Element<'a, Message> {
    container(container(content).width(Fill).height(height))
        .padding(Padding {
            top,
            ..Padding::ZERO
        })
        .into()
}

/// `content` drawn `by` further down than where it is laid out. The column around it is there
/// for `keyed::Column` too: that one expects every row to be the same kind of widget.
fn shifted<'a>(content: Element<'a, Message>, by: f32) -> Element<'a, Message> {
    column![content]
        .padding(Padding {
            top: by,
            bottom: -by,
            ..Padding::ZERO
        })
        .into()
}

/// The row that follows the pointer: opaque, over the others.
fn lift<'a>(body: Element<'a, Message>, paint: Paint) -> Element<'a, Message> {
    container(body)
        .width(Fill)
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(paint.panel.into()),
            border: border::rounded(6).width(1).color(paint.line),
            shadow: Shadow {
                color: Color::BLACK.scale_alpha(0.25),
                offset: Vector::new(0.0, 3.0),
                blur_radius: 10.0,
            },
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_row_lands_past_the_middles_it_crossed() {
        // Tops 0, 32, 64; middles 15, 47, 79.
        let same = [30.0; 3];
        assert_eq!(landing(&same, 0, 0.0), 0);
        assert_eq!(landing(&same, 0, 17.0), 0); // its bottom is at the middle, not past it
        assert_eq!(landing(&same, 0, 18.0), 1);
        assert_eq!(landing(&same, 0, 64.0), 2);
        assert_eq!(landing(&same, 2, 46.0), 1);
        assert_eq!(landing(&same, 2, 0.0), 0);
        assert_eq!(landing(&[30.0], 0, 0.0), 0);
    }

    #[test]
    fn rows_of_different_heights_do_not_flip_back() {
        // A drag swaps the two rows; from then on the list is in the new order.
        let (mut heights, mut place) = ([30.0, 50.0], 0);
        let mut swaps = 0;
        // Down slowly and back up.
        for step in (0..=52).chain((0..=52).rev()) {
            let to = landing(&heights, place, step as f32);
            if to != place {
                heights.swap(place, to);
                (place, swaps) = (to, swaps + 1);
            }
        }
        assert_eq!((place, swaps), (0, 2));
    }
}
