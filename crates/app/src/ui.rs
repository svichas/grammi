//! What the app's own controls share: icons, the colors they take from the terminal theme,
//! the way they move, and a few small widgets.

use std::time::{Duration, Instant};

use grammi_core::alacritty_terminal::vte::ansi::Rgb;
use iced::advanced::layout::{self, Layout};
use iced::advanced::text::Paragraph as _;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{self, Clipboard, Shell, renderer};
use iced::alignment::Vertical;
use iced::animation::Easing;
use iced::keyboard::{self, key::Physical};
use iced::widget::text::{Shaping, Wrapping};
use iced::widget::{
    Button, Text, button, container, mouse_area, opaque, row, scrollable, text, text_input, tooltip,
};
use iced::{
    Animation, Border, Center, Color, Element, Event, Fill, Font, Length, Padding, Point,
    Rectangle, Renderer, Shadow, Size, Vector, border, mouse,
};

use crate::actions::Action;
use crate::theme::Theme;
use crate::{Message, UI_FONT};

/// How long every move takes (BRIEF §5: at most 150 ms).
const MOVE: Duration = Duration::from_millis(150);
/// The [`Icon`] glyphs, drawn by `scripts/icons.swift`.
pub const ICONS: &[u8] = include_bytes!("../../../assets/fonts/icons.ttf");
pub const ICON_FONT: Font = Font::with_name("grammi icons");

/// In the order of `scripts/icons.swift`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Icon {
    Sidebar = 0xe900,
    Search,
    Plus,
    Close,
    Prompt,
    Server,
    Branch,
    Clock,
    Snippet,
    Bolt,
    Up,
    Down,
    Warning,
    Check,
    Bell,
    Dots,
    Sliders,
    Keyboard,
    SplitRight,
    SplitDown,
    Zoom,
    Pencil,
    Copy,
    Clipboard,
    Clear,
    Text,
    Screen,
    Undo,
    Panes,
    Select,
}

impl Icon {
    pub fn glyph(self) -> char {
        char::from_u32(self as u32).expect("private use area")
    }
}

/// `icon` in a box of `size` points.
pub fn icon<'a>(icon: Icon, size: f32, color: Color) -> Text<'a> {
    text(icon.glyph())
        .font(ICON_FONT)
        .shaping(Shaping::Basic)
        .size(size)
        .line_height(1.0)
        .color(color)
}

/// The colors of the controls, all from the terminal theme, so a user's theme fits too.
#[derive(Clone, Copy)]
pub struct Paint {
    pub ink: Color,
    /// Labels that matter less. A mix, not the theme's bright black: some themes make that
    /// the background color.
    pub quiet: Color,
    /// The sidebar.
    pub bar: Color,
    /// Floating panels.
    pub panel: Color,
    /// Text boxes.
    pub field: Color,
    /// Borders and dividers.
    pub line: Color,
    /// The row that is on: the current tab, the palette's selection. See-through, as it is
    /// drawn over its row.
    pub chip: Color,
    /// The row or button under the pointer.
    pub hover: Color,
    pub accent: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
}

impl Paint {
    pub fn new(theme: &Theme) -> Self {
        let tint = |amount| mix(theme.background, theme.foreground, amount);
        let ink = rgb(theme.foreground);
        let light = |c: Rgb| u16::from(c.r) + u16::from(c.g) + u16::from(c.b);
        // What floats is lighter than what it floats over, in both kinds of theme.
        let panel = if light(theme.background) < light(theme.foreground) {
            tint(0.05)
        } else {
            let white = Rgb {
                r: 255,
                g: 255,
                b: 255,
            };
            mix(theme.background, white, 0.7)
        };
        Self {
            ink,
            quiet: tint(0.75),
            bar: tint(0.045),
            panel,
            field: rgb(theme.background),
            line: tint(0.15),
            chip: ink.scale_alpha(0.09),
            hover: ink.scale_alpha(0.05),
            accent: rgb(theme.ansi[4]),
            good: rgb(theme.ansi[2]),
            warn: rgb(theme.ansi[3]),
            bad: rgb(theme.ansi[1]),
        }
    }

    /// The same colors, `amount` of the way in: 0 is invisible.
    pub fn fade(self, amount: f32) -> Self {
        let at = |color: Color| color.scale_alpha(amount);
        Self {
            ink: at(self.ink),
            quiet: at(self.quiet),
            bar: at(self.bar),
            panel: at(self.panel),
            field: at(self.field),
            line: at(self.line),
            chip: at(self.chip),
            hover: at(self.hover),
            accent: at(self.accent),
            good: at(self.good),
            warn: at(self.warn),
            bad: at(self.bad),
        }
    }
}

pub fn rgb(c: Rgb) -> Color {
    Color::from_rgb8(c.r, c.g, c.b)
}

/// `toward` mixed into `from` by `amount` (0 is `from`, 1 is `toward`).
pub fn mix(from: Rgb, toward: Rgb, amount: f32) -> Color {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) / 255.0;
    Color::from_rgb(
        channel(from.r, toward.r),
        channel(from.g, toward.g),
        channel(from.b, toward.b),
    )
}

/// A number that eases to where it is sent.
pub struct Ease(Animation<f32>);

impl Default for Ease {
    fn default() -> Self {
        Self::at(0.0)
    }
}

impl Ease {
    /// At rest at `value`.
    pub fn at(value: f32) -> Self {
        Self(
            Animation::new(value)
                .duration(MOVE)
                .easing(Easing::EaseOutCubic),
        )
    }

    /// Head for `target`, from wherever it is now. Without `motion` it is there at once.
    pub fn go(&mut self, target: f32, motion: bool, now: Instant) {
        if !motion {
            *self = Self::at(target);
        } else if self.0.value() != target {
            self.0.go_mut(target, now);
        }
    }

    pub fn get(&self, now: Instant) -> f32 {
        self.0.interpolate_with(|value| value, now)
    }

    pub fn moving(&self, now: Instant) -> bool {
        self.0.is_animating(now)
    }
}

/// A box filled with `color`, its corners rounded by `radius`.
pub fn fill(color: Color, radius: f32) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: border::rounded(radius),
        ..container::Style::default()
    }
}

/// A one-line label.
pub fn label<'a>(content: impl text::IntoFragment<'a>, size: f32, color: Color) -> Text<'a> {
    text(content)
        .size(size)
        .color(color)
        .wrapping(Wrapping::None)
}

/// `text` in the app's font, cut to `width` with an ellipsis: iced 0.14 can only clip it.
pub fn fit(mut text: String, size: f32, width: f32) -> String {
    let measure = |content| {
        <Renderer as advanced::text::Renderer>::Paragraph::with_text(advanced::Text {
            content,
            bounds: Size::INFINITE,
            size: size.into(),
            line_height: Default::default(),
            font: UI_FONT,
            align_x: Default::default(),
            align_y: Vertical::Top,
            shaping: Shaping::Auto,
            wrapping: Wrapping::None,
        })
    };
    let whole = measure(&text);
    if whole.min_width() > width {
        // The nearest gap between letters may be half a letter further on.
        let end = width - measure("…").min_width() - size / 2.0;
        if let Some(hit) = whole.hit_test(Point::new(end, size / 2.0)) {
            text.truncate(hit.cursor());
            text.push('…');
        }
    }
    text
}

/// A chord on a keycap.
pub fn keycap<'a>(chord: &'a str, paint: Paint) -> Element<'a, Message> {
    container(label(chord, 11.0, paint.quiet))
        .padding([1, 5])
        .style(move |_| container::Style {
            border: border::rounded(4).width(1).color(paint.line),
            ..container::Style::default()
        })
        .into()
}

/// A button that shows its shape only under the pointer. `on` keeps it filled.
pub fn flat<'a>(
    content: impl Into<Element<'a, Message>>,
    on: bool,
    paint: Paint,
    message: Message,
) -> Button<'a, Message> {
    button(content)
        .style(move |_, status| {
            let fill = match status {
                button::Status::Pressed => Some(paint.chip),
                _ if on => Some(paint.chip),
                button::Status::Hovered => Some(paint.hover),
                _ => None,
            };
            button::Style {
                background: fill.map(Into::into),
                text_color: paint.ink,
                border: border::rounded(6),
                ..button::Style::default()
            }
        })
        .on_press(message)
}

/// An icon button for `action`, with its name and shortcut in a tooltip.
pub fn tool<'a>(action: Action, at: tooltip::Position, paint: Paint) -> Element<'a, Message> {
    let entry = action.entry().expect("an action with a row in the table");
    let button = flat(
        icon(entry.icon, 15.0, paint.quiet),
        false,
        paint,
        Message::Action(action),
    );
    tip(button.padding(5), entry.label, entry.keys[0], at, paint)
}

/// `content` with a tooltip: what it does, and its chord if it has one.
pub fn tip<'a>(
    content: impl Into<Element<'a, Message>>,
    what: &'a str,
    chord: &'a str,
    at: tooltip::Position,
    paint: Paint,
) -> Element<'a, Message> {
    let chord = (!chord.is_empty()).then(|| keycap(chord, paint));
    let words = row![label(what, 12.0, paint.ink)]
        .push(chord)
        .spacing(8)
        .align_y(Center);
    tooltip(content, panel(words, paint).padding([4, 8]), at)
        .gap(4)
        .delay(Duration::from_millis(500))
        .into()
}

/// A box that floats over the terminal.
pub fn panel<'a>(
    content: impl Into<Element<'a, Message>>,
    paint: Paint,
) -> container::Container<'a, Message> {
    container(content).style(move |_| container::Style {
        text_color: Some(paint.ink),
        background: Some(paint.panel.into()),
        border: border::rounded(10).width(1).color(paint.line),
        shadow: Shadow {
            // By the panel's own opacity, so the shadow fades in with it.
            color: Color::BLACK.scale_alpha(0.2 * paint.panel.a),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 20.0,
        },
        ..container::Style::default()
    })
}

/// The look of a text box. Without `boxed` it is bare text, for one that fills its panel.
pub fn field(
    paint: Paint,
    boxed: bool,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let edge = match status {
            text_input::Status::Focused { .. } => paint.accent,
            _ => paint.line,
        };
        text_input::Style {
            background: if boxed {
                paint.field
            } else {
                Color::TRANSPARENT
            }
            .into(),
            border: if boxed {
                border::rounded(6).width(1).color(edge)
            } else {
                Border::default()
            },
            icon: paint.quiet,
            placeholder: paint.quiet,
            value: paint.ink,
            selection: paint.accent.scale_alpha(0.35),
        }
    }
}

/// A thin scrollbar with no track.
pub fn scroll_style(
    paint: Paint,
) -> impl Fn(&iced::Theme, scrollable::Status) -> scrollable::Style {
    move |theme, status| scrollable::Style {
        vertical_rail: scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: paint.ink.scale_alpha(0.25).into(),
                border: border::rounded(2),
            },
        },
        ..scrollable::default(theme, status)
    }
}

/// `content` in front of everything else, `top` from the top of the window. A click beside it
/// sends `close`, and nothing behind it gets a click.
pub fn modal<'a>(
    content: impl Into<Element<'a, Message>>,
    top: f32,
    close: Message,
) -> Element<'a, Message> {
    let content = container(opaque(content))
        .center_x(Fill)
        .height(Fill)
        .padding(Padding {
            top,
            ..Padding::new(16.0)
        });
    mouse_area(content)
        .on_press(close)
        .interaction(mouse::Interaction::Idle)
        .into()
}

/// The magnifier inside a search box.
pub fn search_icon(size: f32) -> text_input::Icon<Font> {
    text_input::Icon {
        font: ICON_FONT,
        code_point: Icon::Search.glyph(),
        size: Some(size.into()),
        spacing: 8.0,
        side: text_input::Side::Left,
    }
}

/// The key whose press the window kept. Its repeats are not for the widgets either: the Enter
/// that picks a command in the palette must not go on to run it in the shell.
#[derive(Default)]
struct Kept(Option<Physical>);

impl Kept {
    /// Whether this press ends in the window. `keep` says so for the press by itself.
    fn press(&mut self, key: Physical, repeat: bool, keep: bool) -> bool {
        if repeat {
            return keep || self.0 == Some(key);
        }
        self.0 = keep.then_some(key);
        keep
    }
}

/// Hears every event before the widgets under it: a focused text box would type the letter of
/// a ⌘ chord and keep Esc. It draws nothing. It goes last in the window's stack, which hands
/// events out from the top.
pub struct Watch<F> {
    /// The message for an event, if any, and whether the event ends there.
    pub hear: F,
    pub pointer: mouse::Interaction,
}

impl<F> Widget<Message, iced::Theme, Renderer> for Watch<F>
where
    F: Fn(&Event) -> (Option<Message>, bool),
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Kept>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Kept::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let (message, mut keep) = (self.hear)(event);
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            physical_key,
            repeat,
            ..
        }) = event
        {
            let kept = tree.state.downcast_mut::<Kept>();
            keep = kept.press(*physical_key, *repeat, keep);
        }
        if let Some(message) = message {
            shell.publish(message);
        }
        if keep {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        self.pointer
    }

    fn draw(
        &self,
        _: &Tree,
        _: &mut Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
    }
}

impl<'a, F> From<Watch<F>> for Element<'a, Message>
where
    F: Fn(&Event) -> (Option<Message>, bool) + 'a,
{
    fn from(watch: Watch<F>) -> Self {
        Element::new(watch)
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::graphics::text::cosmic_text::{Attrs, Buffer, Family, Metrics, Shaping};
    use iced::advanced::graphics::text::font_system;

    use super::*;

    #[test]
    fn every_icon_has_a_glyph() {
        let mut system = font_system().write().unwrap();
        system.load_font(ICONS.into());
        let fonts = system.raw();
        let last = Icon::Select as u32;
        for code in Icon::Sidebar as u32..=last + 1 {
            let mut buffer = Buffer::new(fonts, Metrics::new(16.0, 16.0));
            let glyph = char::from_u32(code).unwrap().to_string();
            let attrs = Attrs::new().family(Family::Name("grammi icons"));
            buffer.set_text(fonts, &glyph, &attrs, Shaping::Basic, None);
            buffer.shape_until_scroll(fonts, false);
            let id = buffer.layout_runs().next().unwrap().glyphs[0].glyph_id;
            // One past the last icon there is none, so the enum and the font are the same length.
            assert_eq!(id != 0, code <= last, "U+{code:X}");
        }
    }

    #[test]
    fn a_name_too_long_ends_in_an_ellipsis_inside_its_place() {
        let fits = |text: &str, width| fit(text.into(), 13.0, width);
        assert_eq!(fits("main", 120.0), "main");
        assert_eq!(fits("", 120.0), "");
        for text in [
            "a very long title that does not fit",
            "WWWWWWWWWWWWWWWWWWWW",
            "日本語日本語日本語日本語",
        ] {
            let cut = fits(text, 120.0);
            let kept = cut.strip_suffix('…').expect("an ellipsis");
            assert!(text.starts_with(kept) && kept.chars().count() > 5, "{cut}");
            // It fits now, so there is nothing more to cut.
            assert_eq!(fits(&cut, 120.0), cut);
        }
    }

    #[test]
    fn the_repeats_of_a_kept_key_are_kept_too() {
        use keyboard::key::Code;
        let (enter, down) = (Physical::Code(Code::Enter), Physical::Code(Code::ArrowDown));
        let mut kept = Kept::default();
        // Enter picks a command and closes the palette, and is still held.
        assert!(kept.press(enter, false, true));
        assert!(kept.press(enter, true, false));
        // Pressed again it is for the shell, and so are its repeats.
        assert!(!kept.press(enter, false, false));
        assert!(!kept.press(enter, true, false));
        assert!(!kept.press(down, true, false));
    }

    #[test]
    fn an_ease_turns_around_midway_and_stops() {
        let start = Instant::now();
        let mut ease = Ease::at(0.0);
        ease.go(100.0, true, start);
        let half = start + MOVE / 2;
        let there = ease.get(half);
        assert!(ease.moving(half) && there > 50.0 && there < 100.0);
        // Sent back halfway, it leaves from where it is, without a jump.
        ease.go(0.0, true, half);
        assert!((ease.get(half) - there).abs() < 0.01);
        let end = half + MOVE;
        assert!(!ease.moving(end));
        assert_eq!(ease.get(end), 0.0);
        // With motion off it is there at once.
        ease.go(7.0, false, end);
        assert!(!ease.moving(end));
        assert_eq!(ease.get(end), 7.0);
    }
}
