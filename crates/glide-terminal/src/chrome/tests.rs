use super::*;

#[test]
fn only_the_bottom_corners_of_the_window_are_rounded() {
    let whole = corners(Rectangle { x: 0.0, y: 0.0, width: 1.0, height: 1.0 });
    assert_eq!((whole.bottom_left, whole.bottom_right, whole.top_left), (R3, R3, 0.0));
    let top_right = corners(Rectangle { x: 0.5, y: 0.0, width: 0.5, height: 0.5 });
    assert_eq!(top_right, Radius::default());
}

#[test]
fn compact_find_controls_stay_inside_the_minimum_window_width() {
    use iced::advanced::{layout, widget::Tree};
    fn inside(node: &layout::Node, x: f32, width: f32) {
        let bounds = node.bounds();
        let x = x + bounds.x;
        assert!(x >= -0.01 && x + bounds.width <= width + 0.01, "{x} {bounds:?}");
        for child in node.children() {
            inside(child, x, width);
        }
    }
    let (mut app, _) = App::with_launch(crate::session::Launch::default());
    app.window.size = Size::new(420.0, 260.0);
    app.find = Some(crate::app::Find::default());
    let find = find_view(&app).expect("a find session is open");
    let mut view = find_bar(&app, &find, true);
    let mut tree = Tree::new(&view);
    let renderer = iced::Renderer::Secondary(iced_tiny_skia::Renderer::new(crate::MONO, iced::Pixels(13.0)));
    let node =
        view.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(420.0, 84.0)));
    inside(&node, 0.0, 420.0);
}
