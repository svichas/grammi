//! Cmd+K. A command is inserted, an action runs, and a host opens `ssh`.
//! A history row or a snippet is never executed.

use std::time::Instant;

use grammi_features::{Item, ItemKind, Match};
use iced::mouse::ScrollDelta;
use iced::widget::text::{Span, Wrapping};
use iced::widget::{
    Id, Stack, column, container, mouse_area, rich_text, row, space, span, text_input,
};
use iced::{Center, Element, Fill, Font, Padding};

use crate::actions::{self, Action};
use crate::ui::{self, Ease, Icon, Paint, icon, keycap, label};
use crate::{Message, UI_FONT};

/// How many rows the panel shows at most.
const VISIBLE: usize = 8;
/// Height of a row.
const ROW: f32 = 34.0;
/// How far the panel is from the top of the window.
const TOP: f32 = 80.0;
/// Height of what is around the rows: the search box, the hints and the space below the panel.
const AROUND: f32 = 116.0;

pub struct Palette {
    pub query: String,
    pub selected: usize,
    pub items: Vec<Item>,
    /// Which of `items` the panel lists, best match first.
    pub shown: Vec<Match>,
    /// The part of a row the wheel has turned since it last moved the selection.
    pub wheel: f32,
    /// The highlight, in rows from the top of the panel.
    pub mark: Ease,
}

impl Palette {
    /// The wheel moves the selection, by whole rows.
    pub fn scroll(&mut self, rows: f32) {
        let turned = self.wheel + rows;
        self.wheel = turned.fract();
        self.selected = move_by(self.selected, self.shown.len(), -turned.trunc() as i32);
    }
}

/// What Enter does with the selected row.
#[derive(Debug)]
pub enum Pick {
    Insert(String),
    Run(Action),
    /// Open this host with `/usr/bin/ssh`.
    Ssh(String),
}

/// Actions are matched by their label, so that is the text of their items.
fn action(item: &Item) -> Option<&'static actions::Entry> {
    let found = actions::all().find(|entry| entry.label == item.text);
    found.filter(|_| item.kind == ItemKind::Action)
}

pub fn choose(items: &[Item], shown: &[Match], selected: usize) -> Option<Pick> {
    let item = items.get(shown.get(selected)?.item)?;
    match &item.kind {
        ItemKind::Action => action(item).map(|entry| Pick::Run(entry.action)),
        ItemKind::Host => Some(Pick::Ssh(item.text.clone())),
        _ => Some(Pick::Insert(item.text.clone())),
    }
}

/// All of them, in their own order: what an empty query lists.
pub fn unfiltered(len: usize) -> Vec<Match> {
    let row = |item| Match {
        item,
        score: 0,
        indices: Vec::new(),
    };
    (0..len).map(row).collect()
}

pub fn move_by(selected: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    (selected as i32 + delta).clamp(0, len as i32 - 1) as usize
}

/// The slice of `shown` that fits in the panel in a window this `high`, keeping `selected`
/// inside it.
pub fn window(len: usize, selected: usize, high: f32) -> std::ops::Range<usize> {
    let fit = ((high - TOP - AROUND) / ROW) as usize;
    let rows = fit.clamp(1, VISIBLE);
    if len <= rows {
        return 0..len;
    }
    let start = selected.saturating_sub(rows / 2).min(len - rows);
    start..start + rows
}

/// The first line of `text`, cut where it changes between matched and not. `matched` holds
/// the positions of the matched characters, in order.
fn pieces(text: &str, matched: &[u32]) -> Vec<(String, bool)> {
    let mut pieces: Vec<(String, bool)> = Vec::new();
    let line = text.lines().next().unwrap_or_default();
    for (at, c) in line.chars().enumerate() {
        let hit = matched.binary_search(&(at as u32)).is_ok();
        match pieces.last_mut() {
            Some((piece, on)) if *on == hit => piece.push(c),
            _ => pieces.push((c.into(), hit)),
        }
    }
    if text.trim_end().lines().count() > 1 {
        pieces.push((" …".into(), false));
    }
    pieces
}

/// The panel in a window this `high`, `enter` (0 to 1) of the way in.
pub fn view(
    palette: &Palette,
    paint: Paint,
    mono: Font,
    (high, scale): (f32, f32),
    enter: f32,
    now: Instant,
) -> Element<'_, Message> {
    let paint = paint.fade(enter);
    let input = text_input(
        "Search history, snippets, actions, hosts, branches",
        &palette.query,
    )
    .id(Id::new("palette"))
    .icon(ui::search_icon(15.0))
    .on_input(Message::PaletteQuery)
    .padding([12, 14])
    .size(15)
    .style(ui::field(paint, false));

    let rows = window(palette.shown.len(), palette.selected, high).filter_map(|index| {
        let found = &palette.shown[index];
        let item = palette.items.get(found.item)?;
        Some(line(item, &found.indices, index, paint, mono))
    });
    let mut rows: Vec<_> = rows.collect();
    let chip = (!rows.is_empty()).then(|| {
        let shape = container(space().width(Fill).height(ROW)).style(ui::fill(paint.chip, 6.0));
        container(shape).padding(Padding {
            top: palette.mark.get(now) * ROW,
            ..Padding::ZERO
        })
    });
    if rows.is_empty() {
        let none = container(label("No matches", 13.0, paint.quiet));
        rows.push(none.height(ROW).padding([0, 10]).align_y(Center).into());
    }
    let list = Stack::with_children([column(rows).into(), chip.into()]);

    // What Enter does depends on the row, and a command is never run from here.
    let kind = (palette.shown.get(palette.selected))
        .and_then(|found| palette.items.get(found.item))
        .map(|item| &item.kind);
    let hint = |chord, what| row![keycap(chord, paint), label(what, 11.0, paint.quiet)].spacing(5);
    let hints = row![
        kind.map(|kind| match kind {
            ItemKind::Action => hint("⏎", "Run"),
            ItemKind::Host => hint("⏎", "Connect"),
            _ => hint("⏎", "Insert at the prompt"),
        }),
        (kind == Some(&ItemKind::Host)).then(|| hint("⇧⏎", "Connect in a split")),
        hint("↑↓", "Select"),
        hint("esc", "Close"),
    ];
    let rule = || container(space().width(Fill).height(1)).style(ui::fill(paint.line, 0.0));
    let panel = ui::panel(
        column![
            input,
            rule(),
            container(list).padding(6),
            rule(),
            container(hints.spacing(14)).padding([8, 14]),
        ],
        paint,
    );
    let panel = mouse_area(panel.max_width(600))
        .on_press(Message::PaletteFocus)
        .on_scroll(move |delta| {
            Message::PaletteScroll(match delta {
                ScrollDelta::Lines { y, .. } => y,
                // In physical pixels, like everything winit reports from the trackpad.
                ScrollDelta::Pixels { y, .. } => y / scale / ROW,
            })
        });
    // It drops in from a fixed place, so it does not jump while the results change.
    ui::modal(panel, TOP - 10.0 * (1.0 - enter), Message::PaletteClose)
}

/// One row: what it is, its text with the matched letters marked, and its details.
fn line<'a>(
    item: &'a Item,
    matched: &[u32],
    index: usize,
    paint: Paint,
    mono: Font,
) -> Element<'a, Message> {
    let entry = action(item);
    let (shape, kind, font) = match &item.kind {
        ItemKind::History { .. } => (Icon::Clock, "history", mono),
        ItemKind::Snippet => (Icon::Snippet, "snippet", mono),
        ItemKind::Branch => (Icon::Branch, "branch", mono),
        ItemKind::Host => (Icon::Server, "ssh", UI_FONT),
        ItemKind::Action => (entry.map_or(Icon::Bolt, |e| e.icon), "action", UI_FONT),
    };
    let text = pieces(&item.text, matched).into_iter().map(|(piece, hit)| {
        let span: Span<'_, (), Font> = span(piece);
        span.color(if hit { paint.accent } else { paint.ink })
    });
    let text = rich_text(text.collect::<Vec<_>>())
        .font(font)
        .size(13)
        .wrapping(Wrapping::None);
    let (folder, failed) = match &item.kind {
        ItemKind::History { cwd, failed } => {
            (cwd.as_ref().and_then(|path| path.file_name()), *failed)
        }
        _ => (None, false),
    };
    let body = row![
        icon(shape, 15.0, paint.quiet),
        container(text).width(Fill).clip(true),
        failed.then(|| {
            row![
                icon(Icon::Warning, 12.0, paint.bad),
                label("failed", 11.0, paint.bad)
            ]
            .spacing(4)
            .align_y(Center)
        }),
        folder.map(|name| label(name.to_string_lossy(), 11.0, paint.quiet)),
        entry.map(|entry| keycap(entry.keys[0], paint)),
        label(kind, 11.0, paint.quiet),
    ];
    ui::flat(
        body.spacing(10).height(Fill).align_y(Center),
        false,
        paint,
        Message::PalettePick(index),
    )
    .width(Fill)
    .height(ROW)
    .padding([0, 10])
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: ItemKind, text: &str) -> Item {
        Item {
            kind,
            text: text.into(),
        }
    }

    #[test]
    fn enter_inserts_history_and_runs_an_action() {
        let history = ItemKind::History {
            cwd: None,
            failed: false,
        };
        let items = vec![
            item(history, "New tab"),
            item(ItemKind::Action, "New tab"),
            item(ItemKind::Host, "example"),
        ];
        let shown = unfiltered(items.len());
        match choose(&items, &shown, 0) {
            Some(Pick::Insert(text)) => assert_eq!(text, "New tab"),
            other => panic!("history: {other:?}"),
        }
        match choose(&items, &shown, 1) {
            Some(Pick::Run(Action::NewTab)) => {}
            other => panic!("action: {other:?}"),
        }
        match choose(&items, &shown, 2) {
            Some(Pick::Ssh(host)) => assert_eq!(host, "example"),
            other => panic!("host: {other:?}"),
        }
        assert!(choose(&items, &[], 0).is_none());
    }

    #[test]
    fn the_window_keeps_the_selection_on_screen() {
        assert_eq!(window(3, 2, 600.0), 0..3);
        assert_eq!(window(20, 0, 600.0), 0..VISIBLE);
        assert!(window(20, 19, 600.0).contains(&19));
        // Fewer in a low window, and always the selected one.
        assert_eq!(window(20, 10, 370.0), 8..13);
        assert_eq!(window(20, 10, 50.0), 10..11);
        assert_eq!(move_by(0, 4, -1), 0);
        assert_eq!(move_by(1, 4, 1), 2);
    }

    #[test]
    fn the_wheel_moves_the_selection_by_whole_rows() {
        let mut palette = Palette {
            query: String::new(),
            selected: 0,
            items: Vec::new(),
            shown: unfiltered(5),
            wheel: 0.0,
            mark: Ease::default(),
        };
        let mut turn = |rows| {
            palette.scroll(rows);
            palette.selected
        };
        // Down is negative. Small turns add up.
        assert_eq!([turn(-0.5), turn(-0.25), turn(-0.25)], [0, 0, 1]);
        assert_eq!([turn(-9.0), turn(1.0)], [4, 3]);
    }

    #[test]
    fn matched_letters_are_marked_on_the_first_line() {
        let show = |text, matched: &[u32]| {
            let pieces = pieces(text, matched).into_iter();
            let mark = |(piece, hit)| if hit { format!("[{piece}]") } else { piece };
            pieces.map(mark).collect::<String>()
        };
        assert_eq!(show("git status", &[0, 1, 2, 4]), "[git] [s]tatus");
        assert_eq!(show("ls", &[]), "ls");
        assert_eq!(show("écho é", &[5]), "écho [é]");
        // A command of several lines shows its first, and a match further down is not on it.
        assert_eq!(
            show("for f in *; do\necho $f\ndone\n", &[0, 16]),
            "[f]or f in *; do …"
        );
        assert_eq!(show("ls\n", &[]), "ls");
    }
}
