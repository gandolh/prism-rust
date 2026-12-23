//! Finds out which renderer iced ended up with. `iced::system::information()` needs the `sysinfo`
//! feature, which would be measured too; a widget being drawn is handed the renderer itself.

use std::sync::{Mutex, PoisonError};

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{mouse, renderer};
use iced::{Element, Length, Rectangle, Renderer, Size, Theme};

static DRAWN_BY: Mutex<&str> = Mutex::new("none");

pub fn drawn_by() -> &'static str {
    *DRAWN_BY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Draws nothing. It fills its place, because rows, columns and stacks skip what has no size.
struct Probe;

pub fn probe<'a, Message: 'a>() -> Element<'a, Message> {
    Element::new(Probe)
}

impl<Message> Widget<Message, Theme, Renderer> for Probe {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let name = match renderer {
            Renderer::Primary(_) => "wgpu",
            Renderer::Secondary(_) => "tiny-skia",
        };
        *DRAWN_BY.lock().unwrap_or_else(PoisonError::into_inner) = name;
    }
}
