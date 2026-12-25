//! What a person does with bookmarks. What shows them is made the first time that somebody needs it, and goes away after.

pub mod bar;
pub mod editor;
pub mod import;
pub mod menu;
pub mod star;
pub mod window;

use std::cell::{Cell, OnceCell, RefCell};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::Address;
use bruma_core::bookmarks::file;
use bruma_core::bookmarks::{BAR, Kept, Mark, New, address_to_keep};
use bruma_core::search::Engine;
use bruma_core::tabs::Placement;

use crate::bookmarks::bar::BookmarkBar;
use crate::bookmarks::editor::Editor;
use crate::bookmarks::import::Import;
use crate::bookmarks::menu::Menus;
use crate::bookmarks::star::Star;
use crate::bookmarks::window::BookmarkWindow;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::dialogs::Question;
use crate::page::tab::{Asleep, State};

/// More tabs than these are only for somebody who says so.
const MANY: usize = 20;
const NO_MARK: &str = "no such bookmark";

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Keeps the page in front, unless it is kept already, and opens its name and its folder.
    KeepPage,
    /// In the tab in front, or in one behind it.
    Open(Mark, Behind),
    /// All the pages of a folder, but not the ones of the folders inside. Asks first when they are many.
    OpenAll(Mark),
    /// Opens its name and its folder.
    Edit(Mark),
    Rename(Mark, String),
    /// Gives a page another address.
    Redirect(Mark, String),
    /// To a folder, before what is now at a position there.
    Move(Vec<Mark>, Mark, usize),
    Remove(Vec<Mark>),
    /// Undoes the last deletion.
    Restore,
    /// With a name, in a folder.
    NewFolder(String, Mark),
    ToggleBar,
    ShowAll,
    /// Opens the list of the other browsers.
    ShowImport,
    /// Asks for the file.
    ChooseImport,
    Import(PathBuf),
    /// Asks where.
    ChooseExport,
    Export(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Behind {
    Yes,
    No,
}

/// The commands of the automation protocol. `None` for another name or without what it needs.
pub fn parse(name: &str, argument: &str) -> Option<Action> {
    let (first, rest) = argument.split_once(' ').unwrap_or((argument, ""));
    let mark = || first.parse::<Mark>().ok();
    let marks = |text: &str| -> Option<Vec<Mark>> {
        let marks = text.split(',').map(|mark| mark.parse().ok());
        marks.collect()
    };
    Some(match name {
        "keep-page" => Action::KeepPage,
        "open-bookmark" if rest == "behind" => Action::Open(mark()?, Behind::Yes),
        "open-bookmark" => Action::Open(mark()?, Behind::No),
        "open-bookmarks-of" => Action::OpenAll(mark()?),
        "edit-bookmark" => Action::Edit(mark()?),
        "rename-bookmark" => Action::Rename(mark()?, rest.into()),
        "redirect-bookmark" => Action::Redirect(mark()?, rest.into()),
        "move-bookmarks" => {
            let (folder, index) = rest.split_once(' ')?;
            Action::Move(marks(first)?, folder.parse().ok()?, index.parse().ok()?)
        }
        "remove-bookmarks" => Action::Remove(marks(first)?),
        "restore-bookmarks" => Action::Restore,
        "new-bookmark-folder" => Action::NewFolder(rest.into(), mark()?),
        "toggle-bookmark-bar" => Action::ToggleBar,
        "show-bookmarks" => Action::ShowAll,
        "show-import" => Action::ShowImport,
        "import-bookmarks" if !argument.is_empty() => Action::Import(argument.into()),
        "export-bookmarks" if !argument.is_empty() => Action::Export(argument.into()),
        _ => return None,
    })
}

/// What `Browser` keeps for the bookmarks.
pub struct Bookmarks {
    pub kept: Kept,
    pub star: OnceCell<Star>,
    pub menus: OnceCell<Retained<Menus>>,
    pub bar: RefCell<Option<Retained<BookmarkBar>>>,
    pub editor: RefCell<Option<Retained<Editor>>>,
    pub window: RefCell<Option<Retained<BookmarkWindow>>>,
    pub import: Import,
    /// Where the last page went, for the next one.
    folder: Cell<Mark>,
    /// Whether a person knows that the last changes are not in the file.
    said_unsaved: Cell<bool>,
}

impl Bookmarks {
    /// In memory without a `profile`.
    pub fn open(profile: Option<&Path>) -> Self {
        Self {
            kept: Kept::open(profile),
            star: OnceCell::new(),
            menus: OnceCell::new(),
            bar: RefCell::default(),
            editor: RefCell::default(),
            window: RefCell::default(),
            import: Import::default(),
            folder: Cell::new(BAR),
            said_unsaved: Cell::default(),
        }
    }

    /// Everything that a menu or a button of the bookmarks does goes through it.
    pub fn menus(&self) -> &Menus {
        self.menus.get().expect("the browser is open")
    }
}

impl Browser {
    /// Puts the star in the address, and the bookmarks in the menu bar.
    pub fn connect_bookmarks(&self, app: &NSApplication) {
        let marks = self.bookmarks();
        let menus = marks.menus.get_or_init(|| Menus::new(self));
        menus.fill_menu_bar(app);
        marks
            .star
            .get_or_init(|| Star::new(self.address_field(), menus));
    }

    /// How a bookmark writes the address of the page in front.
    fn address_in_front(&self) -> Option<String> {
        let url = self.url_of(&self.page())?;
        address_to_keep(&url.absoluteString()?.to_string())
    }

    pub fn can_act_on_bookmarks(&self, action: &Action) -> bool {
        match action {
            Action::KeepPage => self.address_in_front().is_some(),
            Action::ChooseExport => !self.bookmarks().kept.now().is_empty(),
            _ => true,
        }
    }

    /// Whether the item of the menu has a mark.
    pub fn is_on_in_bookmarks(&self, action: &Action) -> bool {
        *action == Action::ToggleBar && self.settings().now().shows_bookmarks
    }

    pub fn act_on_bookmarks(&self, action: Action) -> Result<(), &'static str> {
        let marks = self.bookmarks();
        let kept = &marks.kept;
        let exists = |id| kept.now().get(id).map(|_| ()).ok_or(NO_MARK);
        match action {
            Action::KeepPage => return self.keep_page(),
            Action::Open(id, behind) => return self.open_bookmark(id, behind),
            Action::OpenAll(id) => return self.open_bookmarks_of(id),
            Action::Edit(id) => {
                exists(id)?;
                return self.edit_bookmark(id, true, false);
            }
            Action::ShowAll => {
                self.show_bookmarks();
                return Ok(());
            }
            Action::ShowImport => {
                self.show_import();
                return Ok(());
            }
            Action::ToggleBar => {
                self.settings()
                    .change(|now| now.shows_bookmarks = !now.shows_bookmarks);
                self.place_bookmark_bar();
                return Ok(());
            }
            Action::ChooseImport => {
                self.choose_bookmarks_to_import();
                return Ok(());
            }
            Action::ChooseExport => {
                self.choose_where_to_export_bookmarks();
                return Ok(());
            }
            Action::Export(file) => return self.export_bookmarks(&file),
            Action::Import(file) => self.import_bookmarks(&file)?,
            Action::Rename(id, name) => {
                exists(id)?;
                kept.change(|tree| tree.rename(id, &name));
            }
            Action::Redirect(id, text) => {
                exists(id)?;
                // As in the address bar, but a search is not a bookmark.
                let address = Address::is_host(&text)
                    .then(|| Address::from_typed(&text))
                    .flatten();
                let address = address.map_or(text, |address| address.url(Engine::default()));
                let address = address_to_keep(&address).ok_or("not an address for a bookmark")?;
                kept.change(|tree| tree.redirect(id, address));
            }
            Action::Move(ids, folder, index) => {
                if !kept.change(|tree| tree.move_to(&ids, folder, index)) {
                    return Err("the bookmarks do not go there");
                }
                if marks.editor.borrow().is_some() {
                    marks.folder.set(folder);
                }
            }
            Action::Remove(ids) => {
                if !kept.remove(&ids) {
                    return Err(NO_MARK);
                }
            }
            Action::Restore => {
                if !kept.restore() {
                    return Err("nothing was deleted");
                }
            }
            Action::NewFolder(name, folder) => {
                self.new_bookmark_folder(&name, folder)
                    .ok_or("the folder does not go there")?;
            }
        }
        self.bookmarks_changed();
        Ok(())
    }

    /// Makes everything that shows bookmarks tell the truth.
    fn bookmarks_changed(&self) {
        let marks = self.bookmarks();
        let (bar, window) = (marks.bar.borrow().clone(), marks.window.borrow().clone());
        if let Some(bar) = bar {
            bar.refresh();
        }
        if let Some(window) = window {
            window.refresh();
        }
        self.show_star();
        let is_unsaved = marks.kept.is_unsaved();
        if is_unsaved && !marks.said_unsaved.get() {
            self.say_about_bookmarks(
                "No se pudieron guardar los marcadores",
                "Puede que el disco esté lleno. Los cambios duran hasta que cierres Bruma, o hasta que se puedan guardar.",
            );
        }
        marks.said_unsaved.set(is_unsaved);
    }

    /// Once at the start, or a person would think that they are gone.
    pub fn say_when_bookmarks_broke(&self) {
        if self.bookmarks().kept.was_broken {
            self.say_about_bookmarks(
                "No se pudieron leer los marcadores",
                "El archivo está dañado. Bruma lo guardó en su carpeta con el nombre bookmarks.broken y empezó una lista nueva.",
            );
        }
    }

    fn say_about_bookmarks(&self, title: &str, detail: &str) {
        let question = Question {
            title: title.into(),
            detail: &NSString::from_str(detail),
            accept: "Aceptar",
            can_refuse: false,
            field: None,
        };
        self.show_sheet(question, |_| ());
    }

    /// Fills the star when the page in front is kept.
    pub fn show_star(&self) {
        let marks = self.bookmarks();
        let Some(star) = marks.star.get() else {
            return;
        };
        let address = self.address_in_front();
        let tree = marks.kept.now();
        let own = address.as_deref().and_then(|own| tree.of_address(own));
        drop(tree);
        star.show(address.is_some(), own.is_some());
        let editor = marks.editor.borrow().clone();
        if let Some(editor) = editor {
            editor.follow(own);
        }
    }

    fn keep_page(&self) -> Result<(), &'static str> {
        let address = self.address_in_front().ok_or("no page to keep")?;
        let marks = self.bookmarks();
        let own = marks.kept.now().of_address(&address);
        if let Some(id) = own {
            return self.edit_bookmark(id, false, false);
        }
        let (tabs, active) = self.tabs();
        let name = tabs[active].title().to_string();
        let mut added = None;
        marks.kept.change(|tree| {
            // The last folder may be gone.
            for folder in [marks.folder.get(), BAR] {
                let (name, address) = (name.clone(), address.clone());
                added = added.or_else(|| tree.add(folder, None, New::Page { name, address }));
            }
            added.is_some()
        });
        self.bookmarks_changed();
        self.edit_bookmark(added.ok_or("the page does not fit")?, false, true)
    }

    /// Below its place `in_bar` when it has one, or below the star, which is about the page in front.
    fn edit_bookmark(&self, id: Mark, in_bar: bool, is_new: bool) -> Result<(), &'static str> {
        let marks = self.bookmarks();
        let old = marks.editor.borrow().clone();
        if let Some(old) = old {
            // It keeps the name that it has, and then the bar has other buttons.
            old.close();
        }
        let bar = marks.bar.borrow().clone().filter(|_| in_bar);
        let in_bar = bar.and_then(|bar| Some((bar.place_of(id)?, Retained::into_super(bar))));
        let in_address = || {
            let star = marks.star.get()?.view();
            Some((
                star.bounds(),
                Retained::into_super(Retained::into_super(star.retain())),
            ))
        };
        let own = self.address_in_front();
        let own = own.and_then(|own| marks.kept.now().of_address(&own));
        let is_in_front = in_bar.is_none() && own == Some(id);
        let (place, view) = in_bar.or_else(in_address).ok_or("no address bar")?;
        let editor = Editor::new(self, id, is_new, is_in_front);
        marks.editor.replace(Some(editor.clone()));
        editor.open(place, &view);
        Ok(())
    }

    fn open_bookmark(&self, id: Mark, behind: Behind) -> Result<(), &'static str> {
        let address = {
            let tree = self.bookmarks().kept.now();
            let node = tree.get(id).ok_or(NO_MARK)?;
            node.address().ok_or("a folder")?.to_string()
        };
        match behind {
            Behind::No => {
                let address = Address::from_typed(&address).ok_or(NO_MARK)?;
                self.run(Command::Go(address))
            }
            Behind::Yes => {
                let url = NSURL::URLWithString(&NSString::from_str(&address));
                let request = NSURLRequest::requestWithURL(&*url.ok_or("not a valid address")?);
                let privacy = self.privacy_of(&self.page());
                self.load_in_new_page(&request, Placement::Behind, privacy);
                Ok(())
            }
        }
    }

    fn open_bookmarks_of(&self, id: Mark) -> Result<(), &'static str> {
        let pages: Vec<(String, String)> = {
            let tree = self.bookmarks().kept.now();
            let inside = tree.get(id).ok_or(NO_MARK)?.inside().iter();
            inside
                .filter_map(|node| Some((node.name.clone(), node.address()?.into())))
                .collect()
        };
        if pages.is_empty() {
            return Err("no pages in there");
        }
        if pages.len() <= MANY {
            self.open_all(&pages);
            return Ok(());
        }
        let question = Question {
            title: format!("¿Abrir {} pestañas?", pages.len()),
            detail: ns_string!("Cada una se carga cuando la miras por primera vez."),
            accept: "Abrir",
            can_refuse: true,
            field: None,
        };
        let this = self.retain();
        self.show_sheet(question, move |answer| {
            if answer.is_some() {
                this.open_all(&pages);
                this.sync();
            }
        });
        Ok(())
    }

    /// The first one in front, and the others asleep until somebody looks at them.
    fn open_all(&self, pages: &[(String, String)]) {
        let privacy = self.privacy_of(&self.page());
        let url = |address: &str| NSURL::URLWithString(&NSString::from_str(address));
        let mut pages = pages.iter();
        let first = pages.find_map(|(_, address)| url(address));
        for (name, address) in pages.rev() {
            if let Some(url) = url(address) {
                let asleep = Asleep::at(Some(url)).with_title(name);
                let tab = self.new_tab(State::Asleep(asleep), privacy);
                self.change_tabs(|tabs| tabs.open(tab, Placement::Behind));
            }
        }
        if let Some(first) = first {
            let request = NSURLRequest::requestWithURL(&first);
            self.load_in_new_page(&request, Placement::Front, privacy);
        }
    }

    /// Returns the new one, for whoever wants to give it another name.
    pub fn new_bookmark_folder(&self, name: &str, folder: Mark) -> Option<Mark> {
        let name = match name.trim() {
            "" => "Carpeta nueva",
            name => name,
        };
        let mut added = None;
        self.bookmarks().kept.change(|tree| {
            let (name, inside) = (name.into(), Vec::new());
            added = tree.add(folder, None, New::Folder { name, inside });
            added.is_some()
        });
        self.bookmarks_changed();
        added
    }

    fn show_bookmarks(&self) {
        let marks = self.bookmarks();
        let window = marks.window.borrow().clone();
        let window = window.unwrap_or_else(|| {
            let window = BookmarkWindow::new(self);
            marks.window.replace(Some(window.clone()));
            window
        });
        window.show();
    }

    fn choose_bookmarks_to_import(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setMessage(Some(ns_string!(
            "Elige el archivo HTML con los marcadores que exportaste de Chrome, Brave, Safari o Firefox."
        )));
        panel.setPrompt(Some(ns_string!("Importar")));
        self.choose_file(&panel, Action::Import);
    }

    fn choose_where_to_export_bookmarks(&self) {
        let panel = NSSavePanel::savePanel(self.mtm());
        panel.setNameFieldStringValue(ns_string!("Marcadores.html"));
        panel.setPrompt(Some(ns_string!("Exportar")));
        self.choose_file(&panel, Action::Export);
    }

    fn choose_file(&self, panel: &NSSavePanel, action: fn(PathBuf) -> Action) {
        let (this, chosen) = (self.retain(), panel.retain());
        let done = RcBlock::new(move |response| {
            let file = chosen.URL().and_then(|url| url.to_file_path());
            if let Some(file) = file.filter(|_| response == NSModalResponseOK) {
                this.run_from_window(Command::Bookmarks(action(file)));
            }
        });
        let window = self.other_window_in_use();
        let window = window.unwrap_or_else(|| self.window().retain());
        panel.beginSheetModalForWindow_completionHandler(&window, &done);
    }

    fn import_bookmarks(&self, file: &Path) -> Result<(), &'static str> {
        let Ok(bytes) = read_start(file) else {
            self.say_about_bookmarks(
                "No se pudo leer el archivo",
                "Los marcadores siguen como estaban.",
            );
            return Ok(());
        };
        let imported = file::read(&bytes);
        let Some(imported) = imported.filter(|one| !one.bar.is_empty() || !one.other.is_empty())
        else {
            self.say_about_bookmarks(
                "Ese archivo no tiene marcadores",
                "Expórtalos desde el otro navegador como un archivo HTML, y elige ese archivo.",
            );
            return Ok(());
        };
        let (pages, skipped) = (imported.pages, imported.skipped);
        let mut place = None;
        self.bookmarks().kept.change(|tree| {
            place = Some(file::put(imported, tree));
            true
        });
        let title = match pages {
            1 => "Se importó 1 marcador".into(),
            _ => format!("Se importaron {pages} marcadores"),
        };
        let place = match place {
            Some(file::Place::Folder) => {
                "Están en la carpeta «Importados», dentro de «Otros marcadores»."
            }
            _ => "Están en las mismas carpetas que tenían.",
        };
        let skipped = match skipped {
            0 => String::new(),
            1 => " Uno quedó fuera porque su dirección no es una página.".into(),
            _ => format!(" {skipped} quedaron fuera porque sus direcciones no son páginas."),
        };
        self.say_about_bookmarks(&title, &format!("{place}{skipped}"));
        Ok(())
    }

    fn export_bookmarks(&self, file: &Path) -> Result<(), &'static str> {
        let text = file::write(&self.bookmarks().kept.now());
        let url = NSURL::from_file_path(file).ok_or("not a file")?;
        let written = NSData::with_bytes(text.as_bytes())
            .writeToURL_options_error(&url, NSDataWritingOptions::Atomic);
        if written.is_err() {
            self.say_about_bookmarks(
                "No se pudieron exportar los marcadores",
                "Puede que el disco esté lleno o que no tengas permiso para escribir en esa carpeta.",
            );
        }
        Ok(())
    }
}

/// Not more than what a file with bookmarks can have, and one byte that says that there is more.
fn read_start(file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let most = file::LARGEST as u64 + 1;
    File::open(file)?.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_an_automated_run_asks() {
        let mark = Mark::from;
        for (line, action) in [
            ("keep-page", Some(Action::KeepPage)),
            ("open-bookmark 3", Some(Action::Open(mark(3), Behind::No))),
            (
                "open-bookmark 3 behind",
                Some(Action::Open(mark(3), Behind::Yes)),
            ),
            (
                "rename-bookmark 3 a  b",
                Some(Action::Rename(mark(3), "a  b".into())),
            ),
            (
                "move-bookmarks 3,4 2 0",
                Some(Action::Move(vec![mark(3), mark(4)], mark(2), 0)),
            ),
            (
                "new-bookmark-folder 1 a b",
                Some(Action::NewFolder("a b".into(), mark(1))),
            ),
            (
                "import-bookmarks /a b.html",
                Some(Action::Import("/a b.html".into())),
            ),
            ("move-bookmarks 3 2", None),
            ("remove-bookmarks", None),
            ("open-bookmark x", None),
            ("import-bookmarks", None),
            ("fly", None),
        ] {
            let (name, argument) = line.split_once(' ').unwrap_or((line, ""));
            assert_eq!(parse(name, argument), action, "{line}");
        }
    }
}
