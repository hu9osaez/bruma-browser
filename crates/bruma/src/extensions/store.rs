//! Installs what the person chooses in the Chrome Web Store. `store.js` gives its pages what they look for in Chrome, and
//! `store_bridge.js` brings here what they ask. Any other page gets nothing, whatever it sends: that is decided here.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, Message, sel};
use objc2_foundation::*;
use objc2_web_kit::*;
use serde_json::{Value, json};

use bruma_core::lasting::Privacy;
use bruma_extensions::package::{self, Id, Package};
use bruma_extensions::store::{self, Hash, Offer};

use super::bridge::{NO_CALL, Reply};
use super::{NOT_INSTALLED, Outcome, Source, default_icon};
use crate::ask::Asked;
use crate::browser::Browser;
use crate::page::sleep::world;
use crate::page::tab::{Page, url_on_screen};
use crate::ui::spoken::Spoken;
use crate::window::bar::BarButton;

const STORE: &str = "https://chromewebstore.google.com";
/// The name that `store_bridge.js` has for Bruma.
const HANDLER: &str = "store";

pub struct Store {
    /// As the pages say it.
    address: String,
    origin: Origin,
    /// Who has to sign the packages.
    publisher: Hash,
    /// What was asked for each one that is on its way, until its installation ends.
    coming: RefCell<Vec<(Id, Asked)>>,
    button: Spoken<Retained<BarButton>>,
}

impl Default for Store {
    fn default() -> Self {
        Self::new(STORE, store::PUBLISHER).expect("a valid address")
    }
}

impl Store {
    pub fn new(address: &str, publisher: Hash) -> Option<Self> {
        let url = NSURL::URLWithString(&NSString::from_str(address))?;
        Some(Self {
            address: address.into(),
            origin: Origin::of(&url)?,
            publisher,
            coming: RefCell::default(),
            button: Spoken::default(),
        })
    }

    fn is_coming(&self, id: &Id) -> bool {
        self.coming.borrow().iter().any(|(one, _)| one == id)
    }

    /// `asked` ends what was asked before for the same one.
    fn wait_for(&self, id: &Id, asked: Asked) {
        let _old = self.stop_waiting(id);
        self.coming.borrow_mut().push((id.clone(), asked));
    }

    /// Returns what to let go of with nothing borrowed.
    fn stop_waiting(&self, id: &Id) -> Option<Asked> {
        let mut coming = self.coming.borrow_mut();
        let place = coming.iter().position(|(one, _)| one == id)?;
        Some(coming.remove(place).1)
    }
}

#[derive(Debug, PartialEq)]
struct Origin {
    scheme: String,
    host: String,
    /// 0 for the usual one of the scheme.
    port: isize,
}

impl Origin {
    fn of(url: &NSURL) -> Option<Self> {
        Some(Self {
            scheme: url.scheme()?.to_string(),
            host: url.host()?.to_string(),
            port: url.port().map_or(0, |port| port.integerValue()),
        })
    }

    fn of_frame(frame: &WKFrameInfo) -> Self {
        unsafe {
            let origin = frame.securityOrigin();
            Self {
                scheme: origin.protocol().to_string(),
                host: origin.host().to_string(),
                port: origin.port(),
            }
        }
    }
}

/// What a page of the store asks.
#[derive(Debug, PartialEq)]
enum Call {
    IsPrivate,
    Status(Id),
    Install(Id),
    /// Chrome installs in two steps, and Bruma did it all in the first one.
    Complete(Id),
    All,
    Remove(Id),
}

impl Call {
    fn parse(text: &str) -> Option<Self> {
        let call: Value = serde_json::from_str(text).ok()?;
        let id = || Id::parse(call["id"].as_str()?);
        Some(match call["call"].as_str()? {
            "isPrivate" => Self::IsPrivate,
            "status" => Self::Status(id()?),
            "install" => Self::Install(id()?),
            "complete" => Self::Complete(id()?),
            "all" => Self::All,
            "remove" => Self::Remove(id()?),
            _ => return None,
        })
    }
}

/// A file of Bruma that goes away with this.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Browser {
    /// Lets `page` talk with Bruma while it shows the store.
    pub fn listen_to_store(&self, page: &WKWebView) {
        let Some(extensions) = self.installed_extensions() else {
            return;
        };
        let mtm = self.mtm();
        let controller = unsafe { page.configuration().userContentController() };
        let origin = json!(extensions.store.address);
        for (code, world) in [
            (include_str!("store.js"), unsafe {
                WKContentWorld::pageWorld(mtm)
            }),
            (include_str!("store_bridge.js"), world(mtm)),
        ] {
            let code = NSString::from_str(&format!("({code})({origin})"));
            unsafe {
                controller.addUserScript(
                    &WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                        WKUserScript::alloc(mtm),
                        &code,
                        WKUserScriptInjectionTime::AtDocumentStart,
                        true,
                        &world,
                    ),
                );
            }
        }
        unsafe {
            controller.addScriptMessageHandlerWithReply_contentWorld_name(
                ProtocolObject::from_ref(self),
                &world(mtm),
                &NSString::from_str(HANDLER),
            );
        }
    }

    pub fn answer_store_page(&self, message: &WKScriptMessage, reply: Reply) {
        let Some(page) = self.store_page_of(message) else {
            return reply(Err("only the store can ask for this".into()));
        };
        let body = unsafe { message.body() };
        let body = body.downcast_ref::<NSString>().map(ToString::to_string);
        let Some(call) = body.and_then(|body| Call::parse(&body)) else {
            return reply(Err(NO_CALL.into()));
        };
        // What else is installed is none of its business.
        let shown = self.extension_shown_in(&page);
        let of_shown = |id: &Id| {
            let id = Some(id).filter(|id| shown.as_ref() == Some(id))?;
            self.extension_info(id)
        };
        match call {
            Call::IsPrivate => reply(Ok((self.privacy_of(&page) == Privacy::Private).into())),
            Call::Status(id) => reply(Ok(match of_shown(&id) {
                Some(info) if info["enabled"] == true => "enabled",
                Some(_) => "disabled",
                None => "installable",
            }
            .into())),
            Call::All => {
                let info = shown.as_ref().and_then(of_shown);
                reply(Ok(info.into_iter().collect()));
            }
            Call::Install(id) => self.install_from_store(id, &page, move |outcome| {
                reply(Ok(
                    json!({ "result": outcome.code(), "reason": outcome.reason() }),
                ));
            }),
            Call::Complete(id) if of_shown(&id).is_some() => reply(Ok(Value::Null)),
            Call::Remove(id) if of_shown(&id).is_some() => {
                let answer = move |removed: bool| {
                    reply(if removed {
                        Ok(Value::Null)
                    } else {
                        Err(t!("extensions.not_removed").into())
                    });
                };
                // It is installed, so there is a question.
                let _ = self.ask_to_remove_extension(&id, Some(&page), answer);
            }
            Call::Complete(_) | Call::Remove(_) => reply(Err(NOT_INSTALLED.into())),
        }
    }

    /// The page that sent `message`, when it is one of the store in a tab, and not something that it has inside.
    fn store_page_of(&self, message: &WKScriptMessage) -> Option<Page> {
        let (page, frame) = unsafe { (message.webView()?, message.frameInfo()) };
        let is_store = Origin::of_frame(&frame) == self.installed_extensions()?.store.origin;
        if !is_store || !unsafe { frame.isMainFrame() } {
            return None;
        }
        self.awake(&page, |awake| awake.page.clone())
    }

    /// The one that a page of the store is about. A private tab is about none, because Bruma tells it nothing.
    fn extension_shown_in(&self, page: &WKWebView) -> Option<Id> {
        let url = url_on_screen(page)?;
        let is_store = Origin::of(&url)? == self.installed_extensions()?.store.origin;
        if !is_store || self.privacy_of(page) == Privacy::Private {
            return None;
        }
        store::shown_in(&url.path()?.to_string())
    }

    /// As `chrome.management` says it.
    fn extension_info(&self, id: &Id) -> Option<Value> {
        let record = self.installed_extensions()?.find(id)?.record;
        Some(json!({
            "id": id.as_str(),
            "name": record.package.name,
            "version": record.package.version,
            "enabled": record.on,
            "type": "extension",
            "installType": "normal",
            "mayDisable": true,
        }))
    }

    /// Tells the open pages about `id` whether it is installed now.
    pub(super) fn tell_store_pages(&self, id: &Id) {
        let change = json!({ "id": id.as_str(), "extension": self.extension_info(id) });
        let code = NSString::from_str(&format!("globalThis.brumaStoreChanged?.({change})"));
        for tab in self.tabs().0 {
            let page = tab.page();
            let about = page.filter(|page| self.extension_shown_in(page).as_ref() == Some(id));
            if let Some(page) = about {
                unsafe {
                    page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                        &code,
                        None,
                        &world(self.mtm()),
                        None,
                    );
                }
            }
        }
    }

    /// Asks the store for `id`, checks what comes and asks the person. `told` learns how it ended, once.
    fn install_from_store(&self, id: Id, page: &Page, told: impl Fn(Outcome) + 'static) {
        let refuse = |reason: &str| told(Outcome::Refused(reason.into()));
        let Some(extensions) = self.installed_extensions() else {
            return refuse(&t!("extensions.cannot_load"));
        };
        if self.privacy_of(page) == Privacy::Private {
            return refuse(&t!("extensions.not_in_private"));
        }
        if extensions.store.is_coming(&id) {
            return told(Outcome::InProgress);
        }
        let (this, own) = (self.retain(), id.clone());
        let source = Source::Store {
            page: page.clone(),
            told: Rc::new(move |outcome| {
                let extensions = this.installed_extensions();
                drop(extensions.and_then(|all| all.store.stop_waiting(&own)));
                this.sync();
                told(outcome);
            }),
        };
        let (this, own, after) = (self.retain(), id.clone(), source.clone());
        let question = store::question(&id);
        let asked = self.asker().get(&question, move |answer| {
            let offer = match answer {
                Some(answer) => Offer::read(&answer, &own).map_err(package::why),
                None => Err(t!("extensions.no_store")),
            };
            match offer {
                Ok(offer) => this.download_from_store(offer, after.clone()),
                Err(reason) => after.end(&this, Outcome::Refused(reason.into())),
            }
        });
        self.wait_for_store(&id, asked, &source);
    }

    fn wait_for_store(&self, id: &Id, asked: Asked, source: &Source) {
        if !asked.is_on_its_way() {
            return source.end(self, Outcome::Refused(t!("extensions.no_store").into()));
        }
        if let Some(extensions) = self.installed_extensions() {
            extensions.store.wait_for(id, asked);
        }
        self.sync();
    }

    fn download_from_store(&self, offer: Offer, source: Source) {
        let Some(extensions) = self.installed_extensions() else {
            return;
        };
        // With the name of a package, the library deletes what a run that ended in the middle left.
        let library = &extensions.library;
        let into = library.path(&library.new_folder());
        let file = Cell::new(Some(Temporary(into.clone())));
        let publisher = extensions.store.publisher;
        let (this, after, wanted) = (self.retain(), source.clone(), offer.clone());
        let asked = self.asker().download(&offer.url, into, move |arrived| {
            let Some(file) = file.take().filter(|_| arrived) else {
                return after.end(&this, Outcome::Refused(t!("extensions.no_store").into()));
            };
            let offer = wanted.clone();
            let unpacked = this.unpack_extension(after.clone(), move |into, languages| {
                store::verify(&file.0, &offer, &publisher)?;
                Package::unpack(&file.0, into, languages)
            });
            // The run has extensions, or nobody would have asked.
            debug_assert!(unpacked.is_ok());
        });
        self.wait_for_store(&offer.id, asked, &source);
    }

    /// The one of the page in front, when Bruma does not have it.
    fn extension_to_install(&self) -> Option<(Id, Page)> {
        let page = self.page();
        let id = self.extension_shown_in(&page)?;
        self.extension_info(&id).is_none().then_some((id, page))
    }

    /// For when the button of the store does nothing, because its pages can change any day.
    pub fn install_shown_extension(&self) -> Result<(), &'static str> {
        let (id, page) = self
            .extension_to_install()
            .ok_or("the page is not about an extension to install")?;
        let this = self.retain();
        self.install_from_store(id, &page, move |outcome| {
            if let Some(reason) = outcome.reason().filter(|_| outcome != Outcome::Cancelled) {
                this.say_not_installed(&reason);
            }
        });
        Ok(())
    }

    /// The button at the end of the address that does it, while there is something to install.
    pub fn store_button(&self) -> Option<Retained<BarButton>> {
        let (id, _) = self.extension_to_install()?;
        let store = &self.installed_extensions()?.store;
        let button = store.button.get_or_make(|| {
            let button = BarButton::new(Some(self), sel!(installShownExtension:), self.mtm());
            let label = say!("extensions.install_shown");
            button.dress(default_icon().as_deref(), &label);
            button
        });
        button.setEnabled(!store.is_coming(&id));
        Some(button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "abcdefghijklmnopabcdefghijklmnop";

    #[test]
    fn reads_what_the_pages_send() {
        let id = || Id::parse(ID).unwrap();
        let sent = |call: &str| json!({ "call": call, "id": ID }).to_string();
        assert_eq!(Call::parse(&sent("install")), Some(Call::Install(id())));
        assert_eq!(Call::parse(&sent("remove")), Some(Call::Remove(id())));
        assert_eq!(Call::parse(r#"{ "call": "all" }"#), Some(Call::All));
        for bad in [
            "",
            "3",
            r#"{ "call": "dance" }"#,
            r#"{ "call": "install" }"#,
            r#"{ "call": "install", "id": "../abc" }"#,
            r#"{ "call": "install", "id": ["abcdefghijklmnopabcdefghijklmnop"] }"#,
        ] {
            assert_eq!(Call::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_store_is_only_one_origin() {
        let origin = |url: &str| {
            let url = NSURL::URLWithString(&NSString::from_str(url))?;
            Origin::of(&url)
        };
        let store = Store::default().origin;
        let own = origin("https://chromewebstore.google.com/detail/a?b#c");
        assert_eq!(own.as_ref(), Some(&store));
        for other in [
            "http://chromewebstore.google.com/",
            "https://chromewebstore.google.com:8443/",
            "https://google.com/",
            "https://chromewebstore.google.com.evil.test/",
            "https://a.chromewebstore.google.com/",
            "https://chromewebstore.google.com@evil.test/",
        ] {
            assert_ne!(origin(other), Some(Store::default().origin), "{other}");
        }
    }
}
