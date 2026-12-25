use eframe::egui;
struct Shell { url: String }
impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::Panel::left("tabs").show(ui, |ui| for i in 0..30 { let _ = ui.selectable_label(i == 0, format!("Pestaña {i} de un sitio cualquiera")); });
        egui::CentralPanel::default().show(ui, |ui| ui.text_edit_singleline(&mut self.url));
    }
}
fn main() -> eframe::Result {
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 860.0]), ..Default::default() };
    eframe::run_native("ui", options, Box::new(|_| Ok(Box::new(Shell { url: "https://es.wikipedia.org/wiki/Niebla".into() }))))
}
