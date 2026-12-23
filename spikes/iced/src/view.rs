//! The screen: a sidebar, and beside it the hero, the installations and the bottom bar.

use iced::widget::{
    button, column, container, image, pick_list, progress_bar, row, scrollable, space, stack, text,
};
use iced::{
    Background, Border, Center, Color, ContentFit, Element, Fill, Theme, border, gradient, window,
};

use crate::common::{self, Installation};
use crate::probe::probe;
use crate::{App, Message};

pub const BACK: Color = Color::from_rgb8(0x14, 0x17, 0x1c);
pub const TEXT: Color = Color::from_rgb8(0xec, 0xef, 0xf4);
pub const ACCENT: Color = Color::from_rgb8(0x2f, 0x8f, 0x5b);
const SIDE: Color = Color::from_rgb8(0x1b, 0x1f, 0x26);
const CARD: Color = Color::from_rgb8(0x20, 0x25, 0x2d);
const LINE: Color = Color::from_rgb8(0x2c, 0x32, 0x3c);
const QUIET: Color = Color::from_rgb8(0x9a, 0xa4, 0xb2);
const ACCENT_HOVER: Color = Color::from_rgb8(0x37, 0xa5, 0x6a);

impl App {
    pub fn view(&self, _window: window::Id) -> Element<'_, Message> {
        let main = column![self.hero(), self.list(), self.bottom_bar()];
        row![self.sidebar(), main].into()
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let name = container(text(common::NAME).size(22))
            .center_x(Fill)
            .center_y(52);
        let pages = common::PAGES.iter().enumerate().map(|(page, name)| {
            let selected = page == self.page;
            let label = container(text(*name).size(15)).center_y(Fill);
            button(label)
                .width(Fill)
                .height(40)
                .padding([0, 14])
                .on_press(Message::Page(page))
                .style(move |_, status| sidebar_item(selected, status))
                .into()
        });
        let account = row![
            container(text("P").size(16))
                .center(32)
                .style(|_| filled(ACCENT, 16.0)),
            column![
                text(common::PLAYER).size(14),
                text("Microsoft account").size(11).color(QUIET),
            ],
        ];
        let account = container(account.spacing(10).align_y(Center))
            .width(Fill)
            .center_y(52)
            .padding([0, 10])
            .style(|_| filled(CARD, 8.0));
        let all = column![
            name,
            column(pages).spacing(4),
            space().height(Fill),
            account
        ];
        container(all.spacing(4))
            .width(220)
            .height(Fill)
            .padding(12)
            .style(|_| filled(SIDE, 0.0))
            .into()
    }

    fn hero(&self) -> Element<'_, Message> {
        let picture = image(self.hero.clone())
            .width(Fill)
            .height(240)
            .content_fit(ContentFit::Cover);
        let shade = container(space()).width(Fill).height(140).style(|_| {
            let shade = gradient::Linear::new(iced::Degrees(180.0))
                .add_stop(0.0, Color { a: 0.0, ..BACK })
                .add_stop(1.0, BACK);
            container::background(shade)
        });
        let title = text(common::PAGES[self.page]).size(32);
        let words = column![title, text(common::SCRIPTS).size(15)].spacing(2);
        // iced's CPU renderer draws a covering picture past its bounds. The stack cuts it off, but
        // not its first layer.
        stack![
            probe(),
            picture,
            container(shade).align_bottom(Fill),
            container(words).align_bottom(Fill).padding([10, 24]),
        ]
        .width(Fill)
        .height(240)
        .clip(true)
        .into()
    }

    fn list(&self) -> Element<'_, Message> {
        let rows = self.installations.iter().map(installation);
        scrollable(column(rows)).width(Fill).height(Fill).into()
    }

    fn bottom_bar(&self) -> Element<'_, Message> {
        let running = self.job.is_some();
        let picker = pick_list(self.choices.as_slice(), Some(&self.choice), Message::Choice);
        let picker = picker
            .width(240)
            .padding([9, 12])
            .text_size(14)
            .menu_height(240);
        let bar = progress_bar(0.0..=1.0, common::fraction(self.files))
            .girth(8)
            .style(|_| progress_bar::Style {
                background: LINE.into(),
                bar: ACCENT.into(),
                border: border::rounded(4),
            });
        let progress = column![text(&self.status).size(14), bar].spacing(10);
        let cancel = text_button("Cancel", 14.0, CARD, LINE)
            .width(84)
            .height(40)
            .on_press_maybe(running.then_some(Message::Cancel));
        let play = text_button("Play", 20.0, ACCENT, ACCENT_HOVER)
            .width(240)
            .height(56)
            .on_press_maybe((!running).then_some(Message::Play));
        let all = row![picker, progress, cancel, play]
            .spacing(20)
            .align_y(Center);
        container(all)
            .height(88)
            .padding([16, 24])
            .style(|_| filled(SIDE, 0.0))
            .into()
    }
}

fn installation(one: &Installation) -> Element<'_, Message> {
    let letter = one.name.get(..1).unwrap_or_default();
    let color = Color::from_rgb8(one.color[0], one.color[1], one.color[2]);
    let icon = container(text(letter).size(17))
        .center(36)
        .style(move |_| filled(color, 6.0));
    let cells = row![
        icon,
        text(&one.name).size(15).width(Fill),
        text(one.version).size(14).width(90).color(QUIET),
        text(one.loader).size(14).width(90).color(QUIET),
    ];
    let line = container(space())
        .width(Fill)
        .height(1)
        .style(|_| filled(LINE, 0.0));
    column![
        container(cells.spacing(14).align_y(Center))
            .center_y(47)
            .padding([0, 24]),
        container(line).padding([0, 24]),
    ]
    .into()
}

fn text_button(
    label: &str,
    size: f32,
    back: Color,
    back_hover: Color,
) -> button::Button<'_, Message> {
    let label = container(text(label).size(size)).center(Fill);
    button(label).padding(0).style(move |_: &Theme, status| {
        let (back, opacity) = match status {
            button::Status::Active => (back, 1.0),
            button::Status::Hovered | button::Status::Pressed => (back_hover, 1.0),
            button::Status::Disabled => (back, 0.45),
        };
        button::Style {
            background: Some(back.scale_alpha(opacity).into()),
            text_color: TEXT.scale_alpha(opacity),
            border: border::rounded(6),
            ..button::Style::default()
        }
    })
}

fn sidebar_item(selected: bool, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let back = if selected {
        Some(ACCENT)
    } else {
        hovered.then_some(LINE)
    };
    button::Style {
        background: back.map(Background::from),
        text_color: if selected || hovered { TEXT } else { QUIET },
        border: border::rounded(6),
        ..button::Style::default()
    }
}

fn filled(color: Color, radius: f32) -> container::Style {
    container::Style {
        border: Border::default().rounded(radius),
        ..container::background(color)
    }
}
