//! Cmd+K. A command is inserted, an action runs, and a host opens `ssh`.
//! A history row or a snippet is never executed.

use grammi_features::{Item, ItemKind};
use iced::widget::{button, column, container, row, text, text_input};
use iced::{Element, Fill, Length};

use crate::terminal::Look;
use crate::{Action, Message};

/// How many rows the panel shows.
const VISIBLE: usize = 8;

pub struct Palette {
    pub query: String,
    pub selected: usize,
    pub items: Vec<Item>,
    /// Indexes into `items`, best match first.
    pub shown: Vec<usize>,
}

/// What Enter does with the selected row.
#[derive(Debug)]
pub enum Pick {
    Insert(String),
    Run(Action),
    /// Open this host with `/usr/bin/ssh`.
    Ssh(String),
}

pub fn choose(items: &[Item], shown: &[usize], selected: usize) -> Option<Pick> {
    let item = items.get(*shown.get(selected)?)?;
    match &item.kind {
        ItemKind::Action => Action::from_name(&item.text).map(Pick::Run),
        ItemKind::Host => Some(Pick::Ssh(item.text.clone())),
        _ => Some(Pick::Insert(item.text.clone())),
    }
}

pub fn move_by(selected: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    (selected as i32 + delta).clamp(0, len as i32 - 1) as usize
}

/// The slice of `shown` that fits in the panel, keeping `selected` inside it.
pub fn window(len: usize, selected: usize) -> std::ops::Range<usize> {
    if len <= VISIBLE {
        return 0..len;
    }
    let start = selected.saturating_sub(VISIBLE / 2).min(len - VISIBLE);
    start..start + VISIBLE
}

/// App actions the palette can run, as `(from_name key, label)`.
pub fn actions() -> &'static [(&'static str, &'static str)] {
    &[
        ("new_tab", "New tab"),
        ("close", "Close pane"),
        ("split_right", "Split right"),
        ("split_down", "Split down"),
        ("zoom_pane", "Zoom pane"),
        ("rename", "Rename tab"),
        ("search_tabs", "Search tabs"),
        ("find", "Find in scrollback"),
        ("copy", "Copy"),
        ("paste", "Paste"),
        ("copy_output", "Copy last output"),
        ("prompt_prev", "Previous prompt"),
        ("prompt_next", "Next prompt"),
        ("zoom_in", "Bigger font"),
        ("zoom_out", "Smaller font"),
        ("zoom_reset", "Reset font size"),
        ("open_config", "Open config"),
    ]
}

pub fn label(item: &Item) -> String {
    match &item.kind {
        ItemKind::Action => actions()
            .iter()
            .find(|(name, _)| *name == item.text)
            .map(|(_, label)| (*label).to_owned())
            .unwrap_or_else(|| item.text.clone()),
        ItemKind::Host => format!("SSH to {}", item.text),
        _ => item.text.clone(),
    }
}

pub fn view<'a>(palette: &'a Palette, look: &'a Look) -> Element<'a, Message> {
    let theme = &look.theme;
    let (ink, quiet, chip, bar) = (
        rgb(theme.foreground),
        rgb(theme.ansi[8]),
        mix(theme.background, theme.foreground, 0.12),
        mix(theme.background, theme.foreground, 0.06),
    );
    let input = text_input(
        "Search history, snippets, actions, hosts, branches",
        &palette.query,
    )
    .id(iced::widget::Id::new("palette"))
    .on_input(Message::PaletteQuery)
    .on_submit(Message::PaletteGo)
    .padding(8)
    .width(Fill);
    let range = window(palette.shown.len(), palette.selected);
    let mut rows = Vec::new();
    for index in range {
        let Some(item) = palette.items.get(palette.shown[index]) else {
            continue;
        };
        let on = index == palette.selected;
        let kind = match &item.kind {
            ItemKind::History { .. } => "history",
            ItemKind::Snippet => "snippet",
            ItemKind::Action => "action",
            ItemKind::Host => "host",
            ItemKind::Branch => "branch",
        };
        let detail = match &item.kind {
            ItemKind::History { cwd, failed } => {
                let folder = cwd
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if *failed {
                    format!("{folder} · failed")
                } else {
                    folder
                }
            }
            _ => String::new(),
        };
        let fill = on.then_some(chip);
        let body = row![
            text(kind).size(12).color(quiet).width(Length::Fixed(64.0)),
            text(label(item)).size(14).color(ink).width(Fill),
            text(detail).size(12).color(quiet),
        ]
        .spacing(8)
        .align_y(iced::alignment::Vertical::Center);
        rows.push(
            button(body)
                .width(Fill)
                .padding([6, 8])
                .style(move |_theme, _status| button::Style {
                    background: fill.map(Into::into),
                    text_color: ink,
                    border: iced::border::rounded(6),
                    ..button::Style::default()
                })
                .on_press(Message::PalettePick(index))
                .into(),
        );
    }
    let panel = container(column![input, column(rows).spacing(2)].spacing(8))
        .padding(12)
        .width(Length::Fixed(560.0))
        .style(move |_| container::Style {
            background: Some(bar.into()),
            border: iced::border::rounded(10),
            text_color: Some(ink),
            ..container::Style::default()
        });
    container(panel)
        .center(Fill)
        .style(|_| container::Style::default())
        .into()
}

fn rgb(c: grammi_core::alacritty_terminal::vte::ansi::Rgb) -> iced::Color {
    iced::Color::from_rgb8(c.r, c.g, c.b)
}

fn mix(
    from: grammi_core::alacritty_terminal::vte::ansi::Rgb,
    toward: grammi_core::alacritty_terminal::vte::ansi::Rgb,
    amount: f32,
) -> iced::Color {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) / 255.0;
    iced::Color::from_rgb(
        channel(from.r, toward.r),
        channel(from.g, toward.g),
        channel(from.b, toward.b),
    )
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
        let items = vec![
            item(
                ItemKind::History {
                    cwd: None,
                    failed: false,
                },
                "ls",
            ),
            item(ItemKind::Action, "new_tab"),
        ];
        match choose(&items, &[0], 0) {
            Some(Pick::Insert(text)) => assert_eq!(text, "ls"),
            other => panic!("history: {other:?}"),
        }
        match choose(&items, &[1], 0) {
            Some(Pick::Run(Action::NewTab)) => {}
            other => panic!("action: {other:?}"),
        }
        let hosts = vec![item(ItemKind::Host, "example")];
        match choose(&hosts, &[0], 0) {
            Some(Pick::Ssh(host)) => assert_eq!(host, "example"),
            other => panic!("host: {other:?}"),
        }
        assert!(choose(&items, &[], 0).is_none());
    }

    #[test]
    fn the_window_keeps_the_selection_on_screen() {
        assert_eq!(window(3, 2), 0..3);
        assert_eq!(window(20, 0), 0..VISIBLE);
        assert!(window(20, 19).contains(&19));
        assert_eq!(move_by(0, 4, -1), 0);
        assert_eq!(move_by(1, 4, 1), 2);
    }
}
