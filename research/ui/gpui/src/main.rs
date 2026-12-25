use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};
use gpui_platform::application;
struct Shell;
impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().bg(rgb(0x202425)).text_color(rgb(0xdddddd)).text_sm()
            .child(div().w(px(220.)).h_full().flex().flex_col().children((0..30).map(|i| div().px_2().py_1().child(format!("Pestaña {i} de un sitio cualquiera")))))
            .child(div().flex_1().child(div().m_2().p_1().rounded_md().bg(rgb(0x2c3133)).child("https://es.wikipedia.org/wiki/Niebla")))
    }
}
fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(860.)), cx);
        cx.open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |_, cx| cx.new(|_| Shell)).detach();
    });
}
