//! What sites keep on this Mac: cookies, stored data and copies of their files. The person can see who has something and
//! delete it, from one site or from all.
//!
//! Extensions keep theirs in the same store, and nobody who deletes the data of sites expects to lose it. WebKit makes no
//! records of it, so everything here goes record by record: deleting by date would take it too.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_foundation::{NSArray, NSSet, NSString, NSTimer};
use objc2_web_kit::{
    WKWebsiteDataRecord, WKWebsiteDataStore, WKWebsiteDataTypeDiskCache,
    WKWebsiteDataTypeMemoryCache,
};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::dialogs::Question;

type Records = [Retained<WKWebsiteDataRecord>];

#[derive(Clone, Copy)]
enum What {
    Everything,
    /// The ones of its files, which nobody misses.
    Copies,
}

/// What a page wrote just before is not in the records yet, and WebKit only deletes what is in them. The copies of its files
/// are the last to come, a second after the page or more. By then the person may be signing in again, so the rest stays.
const LATE: [(f64, What); 3] = [
    (0.3, What::Everything),
    (1.0, What::Everything),
    (3.0, What::Copies),
];

impl Browser {
    /// Who has something, in alphabetical order. WebKit puts together all the hosts of a domain.
    pub fn find_data_sites(&self, found: impl Fn(Vec<String>) + 'static) {
        self.find_records(What::Everything, move |records| {
            let mut names: Vec<_> = records.iter().map(|record| name(record)).collect();
            names.sort();
            names.dedup();
            found(names);
        });
    }

    fn find_records(&self, what: What, found: impl Fn(&Records) + 'static) {
        let found = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
            // SAFETY: WebKit passes a valid array.
            found(&unsafe { records.as_ref() }.to_vec());
        });
        unsafe {
            let types = kinds(what, self.mtm());
            self.store()
                .fetchDataRecordsOfTypes_completionHandler(&types, &found);
        }
    }

    /// `None` is every site.
    pub fn ask_to_clear_data(&self, site: Option<String>) {
        let title = match &site {
            Some(site) => format!("¿Borrar los datos de {site}?"),
            None => "¿Borrar los datos de todos los sitios?".into(),
        };
        let detail = match &site {
            Some(_) => {
                "Se borran sus cookies, lo que guardó en este Mac y las copias de sus archivos. Si iniciaste sesión ahí, se cierra."
            }
            None => {
                "Se borran las cookies, lo que los sitios guardaron en este Mac y las copias de sus archivos. Se cierran las sesiones que hayas iniciado."
            }
        };
        let detail = format!(
            "{detail} No se puede deshacer.\n\nSe quedan el historial, los ajustes de los sitios, tus descargas y los datos de las extensiones. Las páginas abiertas siguen igual hasta que las recargues."
        );
        let question = Question {
            title,
            detail: &NSString::from_str(&detail),
            accept: "Borrar",
            can_refuse: true,
            field: None,
        };
        let this = self.retain();
        self.show_sheet(question, move |answer| {
            if answer.is_some() {
                this.run_from_window(Command::ClearData(site.clone()));
            }
        });
    }

    /// `None` is every site.
    pub fn clear_data(&self, site: Option<String>) {
        self.sweep_data(site, What::Everything, LATE.to_vec());
    }

    /// Deletes what WebKit says that there is now, and looks again after each time of `late`.
    fn sweep_data(&self, site: Option<String>, what: What, late: Vec<(f64, What)>) {
        let this = self.retain();
        self.find_records(what, move |records| {
            let is_wanted = |record: &&Retained<WKWebsiteDataRecord>| {
                site.as_ref().is_none_or(|site| name(record) == *site)
            };
            let wanted: Vec<_> = records.iter().filter(is_wanted).cloned().collect();
            let (browser, site, late) = (this.clone(), site.clone(), late.clone());
            let done = RcBlock::new(move || {
                browser.site_data_changed();
                let Some((&(wait, what), late)) = late.split_first() else {
                    return;
                };
                let (browser, site, late) = (browser.clone(), site.clone(), late.to_vec());
                let again =
                    RcBlock::new(move |_| browser.sweep_data(site.clone(), what, late.clone()));
                // SAFETY: the timer fires on this thread, where the browser lives.
                unsafe {
                    NSTimer::scheduledTimerWithTimeInterval_repeats_block(wait, false, &again)
                };
            });
            unsafe {
                let types = kinds(what, this.mtm());
                this.store()
                    .removeDataOfTypes_forDataRecords_completionHandler(
                        &types,
                        &NSArray::from_retained_slice(&wanted),
                        &done,
                    );
            }
        });
    }
}

/// Everything that a site keeps. How long each site was on screen is not among it: macOS keeps that for Screen Time, for all the copies of Bruma together, so it would show sites that kept nothing.
fn kinds(what: What, mtm: MainThreadMarker) -> Retained<NSSet<NSString>> {
    if let What::Copies = what {
        // SAFETY: the names are the ones of WebKit.
        let copies = unsafe { [WKWebsiteDataTypeDiskCache, WKWebsiteDataTypeMemoryCache] };
        return NSSet::from_slice(&copies);
    }
    let all = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let kept = all
        .iter()
        .filter(|kind| kind.to_string() != "WKWebsiteDataTypeScreenTime");
    NSSet::from_retained_slice(&kept.collect::<Vec<_>>())
}

fn name(record: &WKWebsiteDataRecord) -> String {
    unsafe { record.displayName() }.to_string()
}
