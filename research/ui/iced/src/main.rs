use iced::widget::{button, column, row, text, text_input};
#[derive(Default)] struct Shell { url: String }
#[derive(Clone, Debug)] enum Message { Url(String), Tab }
fn update(shell: &mut Shell, message: Message) { if let Message::Url(url) = message { shell.url = url } }
fn view(shell: &Shell) -> iced::Element<'_, Message> {
    let tabs = (0..30).fold(column![].width(220), |c, i| c.push(button(text(format!("Pestaña {i} de un sitio cualquiera")).size(12)).padding(3).on_press(Message::Tab)));
    row![tabs, text_input("https://es.wikipedia.org/wiki/Niebla", &shell.url).on_input(Message::Url)].into()
}
fn main() -> iced::Result { iced::application(Shell::default, update, view).window_size((1280.0, 860.0)).run() }
