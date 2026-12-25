slint::slint! {
    import { LineEdit, Button, VerticalBox, HorizontalBox } from "std-widgets.slint";
    export component Shell inherits Window {
        preferred-width: 1280px; preferred-height: 860px;
        HorizontalLayout {
            VerticalLayout { width: 220px; for i in 30: TouchArea { Text { text: "Pestaña " + i + " de un sitio cualquiera"; } } }
            VerticalLayout { alignment: start; LineEdit { text: "https://es.wikipedia.org/wiki/Niebla"; } }
        }
    }
}
fn main() { Shell::new().unwrap().run().unwrap() }
