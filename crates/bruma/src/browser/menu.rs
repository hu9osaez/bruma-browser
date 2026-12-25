//! The menu bar, as a table.

use std::ffi::CStr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags as Keys, NSMenu, NSMenuItem};
use objc2_foundation::{NSInteger, NSString};

use bruma_core::address::Address;
use bruma_core::address::inner::Inner;
use bruma_core::sites::Rule;

use crate::bookmarks::Action;
use crate::browser::command::Command;

enum Entry {
    Run(&'static str, Keys, &'static str, Command),
    /// A key equivalent that no menu shows.
    Hidden(Keys, &'static str, Command),
    /// A standard action for whatever has the focus.
    Send(&'static str, Keys, &'static str, &'static CStr),
    Separator,
}
use Entry::{Hidden, Run, Send, Separator};

const NONE: Keys = Keys::empty();
const CMD: Keys = Keys::Command;
const CTRL: Keys = Keys::Control;
/// With Shift the key has to be upper case, or AppKit never matches it.
const CMD_SHIFT: Keys = CMD.union(Keys::Shift);
const CTRL_SHIFT: Keys = CTRL.union(Keys::Shift);
const CMD_OPTION: Keys = CMD.union(Keys::Option);
const CMD_CTRL: Keys = CMD.union(CTRL);

const WINDOW_MENU: &str = "Ventana";
pub const HISTORY_MENU: &str = "Historial";
/// The folders go after what the table has.
pub const BOOKMARKS_MENU: &str = "Marcadores";

static MENUS: &[(&str, &[Entry])] = &[
    (
        "Bruma",
        &[
            Send(
                "Acerca de Bruma",
                NONE,
                "",
                c"orderFrontStandardAboutPanel:",
            ),
            Run(
                "Ver la bienvenida",
                NONE,
                "",
                Command::Go(Address::Inner(Inner::Welcome)),
            ),
            Separator,
            Run("Configuración…", CMD, ",", Command::ShowSettings),
            Separator,
            Send("Ocultar Bruma", CMD, "h", c"hide:"),
            Send("Ocultar otros", CMD_OPTION, "h", c"hideOtherApplications:"),
            Send("Mostrar todo", NONE, "", c"unhideAllApplications:"),
            Separator,
            Send("Salir de Bruma", CMD, "q", c"terminate:"),
        ],
    ),
    (
        "Archivo",
        &[
            Run("Nueva pestaña", CMD, "t", Command::NewTab(None)),
            Run(
                "Nueva pestaña privada",
                CMD_SHIFT,
                "N",
                Command::NewPrivateTab(None),
            ),
            Run("Abrir dirección…", CMD, "l", Command::EditAddress),
            Separator,
            Run("Duplicar pestaña", NONE, "", Command::DuplicateTab(None)),
            Run("Cerrar pestaña", CMD, "w", Command::CloseActiveTab),
            Run(
                "Reabrir pestaña cerrada",
                CMD_SHIFT,
                "T",
                Command::ReopenTab,
            ),
            Send("Cerrar ventana", CMD_SHIFT, "W", c"performClose:"),
            Separator,
            Run("Guardar página…", CMD, "s", Command::SavePage),
            Run("Exportar como PDF", NONE, "", Command::ExportPdf),
            Run("Compartir…", NONE, "", Command::Share),
            Run("Imprimir…", CMD, "p", Command::Print),
        ],
    ),
    (
        "Edición",
        &[
            Send("Deshacer", CMD, "z", c"undo:"),
            Send("Rehacer", CMD_SHIFT, "Z", c"redo:"),
            Separator,
            Send("Cortar", CMD, "x", c"cut:"),
            Send("Copiar", CMD, "c", c"copy:"),
            Run("Copiar dirección", CMD_SHIFT, "C", Command::CopyAddress),
            Send("Pegar", CMD, "v", c"paste:"),
            Run("Pegar e ir", NONE, "", Command::PasteAndGo),
            Send(
                "Pegar con el mismo estilo",
                CMD_OPTION.union(Keys::Shift),
                "V",
                c"pasteAsPlainText:",
            ),
            Send("Eliminar", NONE, "", c"delete:"),
            Send("Seleccionar todo", CMD, "a", c"selectAll:"),
            Separator,
            Run("Buscar en la página…", CMD, "f", Command::Find),
            Run("Buscar siguiente", CMD, "g", Command::FindNext),
            Run("Buscar anterior", CMD_SHIFT, "G", Command::FindPrevious),
        ],
    ),
    (
        "Visualización",
        &[
            Run("Recargar", CMD, "r", Command::Reload),
            Run(
                "Recargar sin caché",
                CMD_OPTION,
                "r",
                Command::ReloadWithoutCache,
            ),
            Run("Detener", CMD, ".", Command::Stop),
            Separator,
            Run("Modo lectura", CMD_SHIFT, "R", Command::ToggleReader),
            Separator,
            Run(
                "Bloquear anuncios en este sitio",
                NONE,
                "",
                Command::ToggleRule(Rule::ShowsAds),
            ),
            Run(
                "Mantener despierto este sitio",
                NONE,
                "",
                Command::ToggleRule(Rule::StaysAwake),
            ),
            Run(
                "Presentarse como Chrome en este sitio",
                NONE,
                "",
                Command::ToggleRule(Rule::SeesChrome),
            ),
            Run(
                "Permitir ventanas en este sitio",
                NONE,
                "",
                Command::ToggleRule(Rule::OpensWindows),
            ),
            Separator,
            Run("Pestañas al costado", NONE, "", Command::ToggleColumn),
            Run("Video flotante", CMD_SHIFT, "P", Command::ToggleFloating),
            Run("Detener sonido y video", NONE, "", Command::StopSound(None)),
            Run("Inspector web", CMD_OPTION, "i", Command::ToggleInspector),
            Separator,
            Run("Tamaño real", CMD, "0", Command::ActualSize),
            Run("Ampliar", CMD, "+", Command::ZoomIn),
            Hidden(CMD, "=", Command::ZoomIn),
            Run("Reducir", CMD, "-", Command::ZoomOut),
            Separator,
            Send("Pantalla completa", CMD_CTRL, "f", c"toggleFullScreen:"),
        ],
    ),
    (
        HISTORY_MENU,
        &[
            Run("Atrás", CMD, "[", Command::Back),
            Run("Adelante", CMD, "]", Command::Forward),
            Run("Página de inicio", CMD_SHIFT, "H", Command::GoHome),
            Separator,
            Run("Mostrar todo el historial", CMD, "y", Command::ShowHistory),
            Run("Borrar historial…", NONE, "", Command::AskToClearHistory),
            Run(
                "Borrar datos de los sitios…",
                NONE,
                "",
                Command::AskToClearData(None),
            ),
        ],
    ),
    (
        BOOKMARKS_MENU,
        &[
            Run(
                "Guardar esta página…",
                CMD,
                "d",
                Command::Bookmarks(Action::KeepPage),
            ),
            Run(
                "Mostrar todos los marcadores",
                CMD_OPTION,
                "b",
                Command::Bookmarks(Action::ShowAll),
            ),
            Run(
                "Barra de marcadores",
                CMD_SHIFT,
                "B",
                Command::Bookmarks(Action::ToggleBar),
            ),
            Separator,
            Run(
                "Importar de otro navegador…",
                NONE,
                "",
                Command::Bookmarks(Action::ShowImport),
            ),
            Run(
                "Importar desde un archivo…",
                NONE,
                "",
                Command::Bookmarks(Action::ChooseImport),
            ),
            Run(
                "Exportar marcadores…",
                NONE,
                "",
                Command::Bookmarks(Action::ChooseExport),
            ),
        ],
    ),
    (
        "Extensiones",
        &[
            Run("Instalar extensión…", NONE, "", Command::ChooseExtension),
            Run(
                "Administrar extensiones",
                CMD_OPTION,
                "e",
                Command::ManageExtensions,
            ),
        ],
    ),
    (
        WINDOW_MENU,
        &[
            Send("Minimizar", CMD, "m", c"performMiniaturize:"),
            Send("Zoom", NONE, "", c"performZoom:"),
            Separator,
            Run("Pestaña siguiente", CTRL, "\t", Command::NextTab),
            Run(
                "Pestaña anterior",
                CTRL_SHIFT,
                "\u{19}",
                Command::PreviousTab,
            ),
            Run("Buscar pestaña…", CMD, "k", Command::SearchTabs),
            Run("Descargas", CMD_OPTION, "l", Command::ShowDownloads),
            Run("Consumo", CMD_CTRL, "u", Command::ShowUsage),
            Hidden(CMD, "1", Command::SelectTab(0)),
            Hidden(CMD, "2", Command::SelectTab(1)),
            Hidden(CMD, "3", Command::SelectTab(2)),
            Hidden(CMD, "4", Command::SelectTab(3)),
            Hidden(CMD, "5", Command::SelectTab(4)),
            Hidden(CMD, "6", Command::SelectTab(5)),
            Hidden(CMD, "7", Command::SelectTab(6)),
            Hidden(CMD, "8", Command::SelectTab(7)),
            Hidden(CMD, "9", Command::SelectLastTab),
            Separator,
            Send("Traer todo al frente", NONE, "", c"arrangeInFront:"),
        ],
    ),
];

/// The command of the item that `install` marked with `tag`.
pub fn command(tag: NSInteger) -> Option<&'static Command> {
    let mut entries = MENUS.iter().flat_map(|(_, entries)| *entries);
    match entries.nth(tag.try_into().ok()?)? {
        Run(.., command) | Hidden(.., command) => Some(command),
        Send(..) | Separator => None,
    }
}

/// The item that runs `command`, for another menu.
pub fn again(
    command: &Command,
    target: &AnyObject,
    mtm: MainThreadMarker,
) -> Option<Retained<NSMenuItem>> {
    let mut entries = MENUS.iter().flat_map(|(_, entries)| *entries);
    let tag = entries.position(|entry| matches!(entry, Run(.., own) if own == command))?;
    let entry = MENUS.iter().flat_map(|(_, entries)| *entries).nth(tag)?;
    let item = item(entry, tag as NSInteger, target, mtm);
    item.setKeyEquivalent(&NSString::new());
    Some(item)
}

/// Items with a command send `runMenuItem:` to `target`.
pub fn install(app: &NSApplication, target: &AnyObject) {
    let mtm = app.mtm();
    let bar = NSMenu::new(mtm);
    let mut tag = 0;
    for (title, entries) in MENUS {
        let title = NSString::from_str(title);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
        for entry in *entries {
            menu.addItem(&item(entry, tag, target, mtm));
            tag += 1;
        }
        let holder = NSMenuItem::new(mtm);
        holder.setTitle(&title);
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
        if title.to_string() == WINDOW_MENU {
            app.setWindowsMenu(Some(&menu));
        }
    }
    app.setMainMenu(Some(&bar));
}

fn item(
    entry: &Entry,
    tag: NSInteger,
    target: &AnyObject,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let (title, keys, key, action, target) = match entry {
        Separator => return NSMenuItem::separatorItem(mtm),
        Run(title, keys, key, _) => (*title, keys, key, sel!(runMenuItem:), Some(target)),
        Hidden(keys, key, _) => ("", keys, key, sel!(runMenuItem:), Some(target)),
        Send(title, keys, key, selector) => (*title, keys, key, Sel::register(selector), None),
    };
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(title));
    item.setKeyEquivalent(&NSString::from_str(key));
    item.setKeyEquivalentModifierMask(*keys);
    // SAFETY: the action is `runMenuItem:`, which the target implements, or a standard one for the responder chain.
    unsafe {
        item.setAction(Some(action));
        item.setTarget(target);
    }
    item.setTag(tag);
    if matches!(entry, Hidden(..)) {
        item.setHidden(true);
        item.setAllowsKeyEquivalentWhenHidden(true);
    }
    item
}
