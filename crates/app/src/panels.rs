//! What floats over the terminal: the title strip, find, the paste question, errors and the
//! list of shortcuts. The palette has a module of its own.

use iced::widget::pane_grid::Direction;
use iced::widget::tooltip::Position;
use iced::widget::{Id, column, container, mouse_area, row, scrollable, space, text, text_input};
use iced::{Bottom, Center, Element, Fill, Padding, Right};

use crate::actions::{Action, Entry, GROUPS};
use crate::ui::{self, Icon, Paint, flat, icon, keycap, label};
use crate::{App, Message, TITLE_BAR, sidebar};

/// How far a panel travels while it fades in.
const TRAVEL: f32 = 10.0;
/// Lines of a paste the question shows.
const PREVIEW: usize = 4;

impl App {
    /// The merged title bar: the button for the tab list, and the tab's title while that list
    /// is hidden. The rest of it moves the window, and a double-click there zooms it.
    pub fn strip(&self, paint: Paint) -> Element<'_, Message> {
        let open = self.sidebar.slide.get(self.now);
        // Beside the traffic lights, or at the right end of the open sidebar.
        let (alone, docked) = (78.0, sidebar::WIDTH - 33.0);
        let count = self.desk.tabs.len();
        let place = (count > 1).then(|| format!("{} of {count}", self.desk.current + 1));
        let quiet = paint.quiet.scale_alpha(1.0 - open);
        let title = row![
            label(self.tab_label(self.desk.current), 13.0, quiet),
            self.zoomed(self.desk.current, quiet),
            place.map(|place| label(place, 11.0, quiet)),
        ];
        let strip = row![
            ui::tool(Action::Sidebar, Position::Bottom, paint),
            container(title.spacing(8).align_y(Center))
                .width(Fill)
                .clip(true),
        ];
        let strip = container(strip.spacing(8).align_y(Center))
            .width(Fill)
            .height(TITLE_BAR)
            .align_y(Center)
            .padding(Padding {
                left: alone + (docked - alone) * open,
                right: 12.0,
                ..Padding::ZERO
            });
        mouse_area(strip).on_press(Message::Strip).into()
    }

    pub fn find_panel(&self, paint: Paint) -> Option<Element<'_, Message>> {
        let find = self.find.as_ref()?;
        let enter = self.entering.find.get(self.now);
        let paint = paint.fade(enter);
        let input = text_input("Find", &find.query)
            .id(Id::new("find"))
            .icon(ui::search_icon(13.0))
            .on_input(Message::FindQuery)
            .on_submit(Message::FindStep(true))
            .padding([5, 8])
            .size(13)
            .width(220)
            .style(ui::field(paint, true));
        let regex = flat(
            label(
                ".*",
                13.0,
                if find.regex {
                    paint.accent
                } else {
                    paint.quiet
                },
            ),
            find.regex,
            paint,
            Message::FindRegex,
        );
        let close = flat(
            icon(Icon::Close, 15.0, paint.quiet),
            false,
            paint,
            Message::FindClose,
        );
        let below = Position::Bottom;
        let content = row![
            input,
            (!find.note.is_empty()).then(|| label(find.note, 12.0, paint.warn)),
            ui::tip(
                regex.padding([4, 6]),
                "Regular expression",
                "",
                below,
                paint
            ),
            ui::tool(Action::FindPrev, below, paint),
            ui::tool(Action::FindNext, below, paint),
            ui::tip(close.padding(5), "Close", "esc", below, paint),
        ];
        let panel = ui::panel(content.spacing(4).align_y(Center), paint).padding(6);
        let place = container(iced::widget::opaque(panel))
            .width(Fill)
            .align_x(Right)
            .padding(Padding {
                top: TITLE_BAR + 8.0 - TRAVEL * (1.0 - enter),
                right: 12.0,
                ..Padding::ZERO
            });
        Some(place.into())
    }

    /// A config, theme or shell error. It stays until it is fixed or put away.
    pub fn error_panel(&self, paint: Paint) -> Option<Element<'_, Message>> {
        let error = self.error.as_ref()?;
        let enter = self.entering.error.get(self.now);
        let paint = paint.fade(enter);
        let settings = flat(
            label("Open settings", 12.0, paint.accent),
            false,
            paint,
            Message::Action(Action::OpenConfig),
        );
        let close = flat(
            icon(Icon::Close, 13.0, paint.quiet),
            false,
            paint,
            Message::ErrorClose,
        );
        let content = row![
            icon(Icon::Warning, 16.0, paint.bad),
            container(text(error).size(12).color(paint.ink)).max_width(460),
            settings.padding([4, 8]),
            close.padding(5),
        ];
        let panel = ui::panel(content.spacing(10).align_y(Center), paint).padding(Padding {
            left: 12.0,
            ..Padding::new(8.0)
        });
        let place = container(iced::widget::opaque(panel))
            .center_x(Fill)
            .height(Fill)
            .align_y(Bottom)
            .padding(Padding {
                bottom: 16.0 - TRAVEL * (1.0 - enter),
                ..Padding::new(16.0)
            });
        Some(place.into())
    }

    /// Several lines may run as soon as they are pasted, so they are shown first.
    pub fn paste_panel(&self, paint: Paint) -> Option<Element<'_, Message>> {
        let (_, body) = self.pending_paste.as_ref()?;
        let enter = self.entering.paste.get(self.now);
        let paint = paint.fade(enter);
        let lines: Vec<&str> = body.trim_end_matches('\n').split('\n').collect();
        let more = lines.len().saturating_sub(PREVIEW);
        let shown = lines.iter().take(PREVIEW).map(|line| {
            let line: String = line.chars().take(200).collect();
            label(line, 12.0, paint.ink).font(self.look.font).into()
        });
        let shown = column(shown)
            .push((more > 0).then(|| label(format!("and {more} more"), 12.0, paint.quiet)))
            .spacing(3);
        let preview = container(shown)
            .width(Fill)
            .padding([8, 10])
            .clip(true)
            .style(move |_| container::Style {
                background: Some(paint.field.into()),
                border: iced::border::rounded(6).width(1).color(paint.line),
                ..container::Style::default()
            });
        let answer = |what, chord, on, message| {
            let words = row![label(what, 13.0, paint.ink), keycap(chord, paint)];
            flat(words.spacing(8).align_y(Center), on, paint, message).padding([5, 10])
        };
        let word = if lines.len() == 1 { "line" } else { "lines" };
        let ask = format!("Paste {} {word}?", lines.len());
        let content = column![
            row![
                icon(Icon::Clipboard, 16.0, paint.quiet),
                label(ask, 14.0, paint.ink)
            ]
            .spacing(8)
            .align_y(Center),
            preview,
            row![
                space().width(Fill),
                answer("Cancel", "esc", false, Message::PasteAnswer(false)),
                answer("Paste", "⏎", true, Message::PasteAnswer(true)),
            ]
            .spacing(6),
        ];
        let panel = ui::panel(content.spacing(12), paint)
            .padding(14)
            .width(Fill)
            .max_width(460);
        let top = 90.0 + TRAVEL * enter;
        Some(ui::modal(panel, top, Message::PasteAnswer(false)))
    }

    /// Every shortcut, from the table that also runs them.
    pub fn sheet(&self, paint: Paint) -> Option<Element<'_, Message>> {
        if !self.sheet {
            return None;
        }
        let enter = self.entering.sheet.get(self.now);
        let paint = paint.fade(enter);
        let [tabs, panes, terminal, view] = GROUPS.each_ref().map(|group| shortcuts(group, paint));
        let columns = row![
            column![tabs, panes].spacing(16).width(Fill),
            column![terminal, view].spacing(16).width(Fill),
        ];
        // Room for the scrollbar in a window too low for the whole list.
        let list = container(columns.spacing(32)).padding(Padding {
            right: 14.0,
            ..Padding::ZERO
        });
        let list = scrollable(list)
            .style(ui::scroll_style(paint))
            .height(iced::Shrink);
        let panel = ui::panel(list, paint)
            .padding([16, 20])
            .width(Fill)
            .max_width(680);
        let top = TITLE_BAR + TRAVEL * enter;
        Some(ui::modal(panel, top, Message::Action(Action::Shortcuts)))
    }
}

/// One group of the sheet. The four directions of a command share a row.
fn shortcuts<'a>(
    (name, entries): &(&'static str, &'static [Entry]),
    paint: Paint,
) -> Element<'a, Message> {
    let line = |what, keys: &[&'static str]| {
        let keys = row(keys.iter().map(|chord| keycap(chord, paint))).spacing(4);
        row![label(what, 12.0, paint.ink).width(Fill), keys]
            .align_y(Center)
            .into()
    };
    let mut lines = vec![label(*name, 11.0, paint.quiet).into()];
    if entries[0].action == Action::NewTab {
        lines.push(line("Go to a tab", &["⌘1 – ⌘9"]));
    }
    for entry in *entries {
        lines.push(match entry.action {
            Action::Focus(Direction::Left) => line("Focus the pane beside", &["⌥⌘ ← → ↑ ↓"]),
            Action::Resize(Direction::Left) => line("Move the divider", &["⌃⌘ ← → ↑ ↓"]),
            Action::Focus(_) | Action::Resize(_) => continue,
            _ => line(entry.label, entry.keys),
        });
    }
    column(lines).spacing(5).into()
}
