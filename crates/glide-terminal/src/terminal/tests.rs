use super::pointer::{releases_grab, scroll_lines};
use super::*;
use crate::session::{Bus, Launch};
use alacritty_terminal::term::Config;
use alacritty_terminal::vte::ansi::Processor;
use glide_sdk::theme::{Accent, Appearance, Tokens};

fn rendered(output: &str, bounds: Rectangle) -> Vec<iced_tiny_skia::Layer> {
    rendered_with(output, bounds, [const { Vec::new() }; 4])
}

fn rendered_with(output: &str, bounds: Rectangle, joined: [Vec<bool>; 4]) -> Vec<iced_tiny_skia::Layer> {
    let (sender, _receiver) = std::sync::mpsc::channel();
    let pane = Pane::spawn(
        PaneId(1),
        &Bus(sender),
        &Launch { command: Some(("cat".into(), Vec::new())), directory: None },
        Config::default(),
    )
    .unwrap();
    let mut processor: Processor = Processor::new();
    processor.advance(&mut *pane.term.lock(), output.as_bytes());
    let palette = crate::profile::Profile::Meridian.palette(&Tokens::new(Appearance::Dark, Accent::Blue));
    let fonts = Fonts { regular: crate::MONO, size: 13.0, line_height: 1.25 };
    let look = Look { palette, fonts, bold_bright: true, accent: Color::WHITE, bookmark: Color::WHITE };
    let terminal = Terminal::new(&pane, look, true);
    let mut tree = Tree::new(&terminal as &dyn Widget<Action, Theme, Renderer>);
    let state = tree.state.downcast_mut::<State>();
    state.metrics = Some(Metrics { font: fonts.regular, size: fonts.size, cell: Size::new(8.0, 16.0), baseline: 13.0 });
    state.joined = joined;
    let mut renderer = Renderer::Secondary(iced_tiny_skia::Renderer::new(crate::MONO, iced::Pixels(13.0)));
    renderer.reset(bounds);
    let node = layout::Node::new(bounds.size());
    terminal.draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &renderer::Style { text_color: Color::WHITE },
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &bounds,
    );
    let Renderer::Secondary(mut renderer) = renderer else { unreachable!() };
    renderer.layers().to_vec()
}

#[test]
fn colored_backgrounds_precede_block_glyphs_and_underlines() {
    let bounds = Rectangle::with_size(Size::new(656.0, 400.0));
    let palette = crate::profile::Profile::Meridian.palette(&Tokens::new(Appearance::Dark, Accent::Blue));
    for (output, point) in
        [("\x1b[?25l\x1b[41m█\x1b[0m", Point::new(4.0, 8.0)), ("\x1b[?25l\x1b[41;4mA\x1b[0m", Point::new(4.0, 15.5))]
    {
        let layers = rendered(output, bounds);
        let colors: Vec<_> = layers
            .iter()
            .flat_map(|layer| &layer.quads)
            .filter(|(quad, _)| quad.bounds.contains(point))
            .map(|(_, background)| *background)
            .collect();
        assert!(colors.contains(&iced::Background::Color(color(palette.ansi[1], 1.0))));
        assert_eq!(colors.last(), Some(&iced::Background::Color(color(palette.foreground, 1.0))));
    }
}

#[test]
fn the_grid_starts_at_the_pane_edge_and_edge_backgrounds_fill_the_remainder_but_the_cursor_does_not() {
    let bounds = Rectangle::with_size(Size::new(656.0, 400.0));
    let palette = crate::profile::Profile::Meridian.palette(&Tokens::new(Appearance::Dark, Accent::Blue));
    let colors_at = |output: &str, point: Point| -> Vec<_> {
        rendered(output, bounds)
            .iter()
            .flat_map(|layer| &layer.quads)
            .filter(|(quad, _)| quad.bounds.contains(point))
            .map(|(_, background)| *background)
            .collect()
    };
    let black = iced::Background::Color(color(palette.ansi[0], 1.0));
    let red = iced::Background::Color(color(palette.ansi[1], 1.0));
    let cursor = iced::Background::Color(color(palette.cursor, 1.0));
    for point in [Point::new(1.0, 1.0), Point::new(654.0, 200.0), Point::new(328.0, 399.0)] {
        assert!(colors_at("\x1b[?25l\x1b[40m\x1b[2J", point).contains(&black), "{point:?}");
    }
    assert!(colors_at("\x1b[?25l\x1b[41mx", Point::new(0.5, 0.5)).contains(&red));
    assert!(!colors_at("\x1b[?25l\x1b[3G\x1b[41mx", Point::new(4.0, 8.0)).contains(&red));
    assert!(colors_at("\x1b[24;1H", Point::new(4.0, 380.0)).contains(&cursor));
    assert!(!colors_at("\x1b[24;1H", Point::new(4.0, 395.0)).contains(&cursor));
}

#[test]
fn osc_background_and_cursor_colors_reach_the_renderer_and_every_layer_is_clipped() {
    let bounds = Rectangle::with_size(Size::new(40.0, 40.0));
    let layers = rendered("\x1b]11;#112233\x07\x1b]12;#445566\x07", bounds);
    let colors: Vec<_> = layers.iter().flat_map(|layer| &layer.quads).map(|(_, background)| *background).collect();
    assert!(colors.contains(&iced::Background::Color(Color::from_rgb8(0x11, 0x22, 0x33))));
    assert!(colors.contains(&iced::Background::Color(Color::from_rgb8(0x44, 0x55, 0x66))));
    assert!(layers.iter().all(|layer| layer.bounds.intersection(&bounds) == Some(layer.bounds)));
}

#[test]
fn only_the_button_that_started_a_grab_can_release_it() {
    let mut state = State { drag: Drag::Select { moved: true, option: false }, ..State::default() };
    assert!(!releases_grab(&state, mouse::Button::Right));
    assert!(releases_grab(&state, mouse::Button::Left));
    state.held = Some(2);
    assert!(!releases_grab(&state, mouse::Button::Left));
    assert!(releases_grab(&state, mouse::Button::Right));
}

#[test]
fn a_selection_dragged_past_an_edge_scrolls_faster_the_farther_the_pointer_is() {
    assert_eq!(scroll_lines(-1.0, 400.0, 16.0), 1);
    assert_eq!(scroll_lines(-40.0, 400.0, 16.0), 3);
    assert_eq!(scroll_lines(401.0, 400.0, 16.0), -1);
    assert_eq!(scroll_lines(9000.0, 400.0, 16.0), -10);
    assert_eq!((scroll_lines(0.0, 400.0, 16.0), scroll_lines(400.0, 400.0, 16.0)), (0, 0));
}

#[test]
fn letters_the_font_covers_share_one_text_and_the_rest_keep_their_own() {
    let bounds = Rectangle::with_size(Size::new(656.0, 400.0));
    let texts = |output: &str, joined: [Vec<bool>; 4]| -> usize {
        rendered_with(output, bounds, joined).iter().map(|layer| layer.text.len()).sum()
    };
    let covered = || [const { Vec::new() }; 4].map(|_: Vec<bool>| vec![true; 0x530 - 0xa1]);
    assert_eq!(texts("\x1b[?25lab їжак", covered()), 1);
    assert_eq!(texts("\x1b[?25lab їжак", [const { Vec::new() }; 4]), 5);
    assert_eq!(texts("\x1b[?25lab їжак中", covered()), 2);
}
