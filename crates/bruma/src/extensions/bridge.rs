//! What extensions ask of Bruma because WebKit does not have it. `bridge.js` asks, with the messages that WebKit lets an
//! extension send to its app.

use objc2_foundation::{NSArray, NSString, ns_string};
use objc2_web_kit::WKWebExtensionContext;
use serde_json::{Map, Value, json};

use bruma_extensions::package::Id;

use crate::browser::Browser;

/// The name of Bruma for `bridge.js`. An extension that wants another app does not find it.
const APP: &str = "app.bruma";
pub const NO_APP: &str = "Specified native messaging host not found.";
pub const NO_CALL: &str = "Bruma does not know that call.";
const NO_PERMISSION: &str = "The manifest does not have the permission for that call.";

pub type Options = Map<String, Value>;
pub type Answer = Result<Value, String>;
/// Gets the text for `bridge.js`.
pub type Reply = Box<dyn Fn(Answer)>;

#[derive(Debug, PartialEq)]
pub enum Call {
    Notify {
        id: String,
        options: Options,
    },
    ChangeNotice {
        id: String,
        options: Options,
    },
    ClearNotice {
        id: String,
    },
    Notices,
    MayNotify,
    /// What happened to the notices since the last time.
    Events,
    OpenDocument {
        url: String,
    },
    CloseDocument,
    HasDocument,
    Contexts,
}

impl Call {
    fn parse(text: &str) -> Option<Self> {
        let call: Value = serde_json::from_str(text).ok()?;
        let text = |key: &str| call[key].as_str().map(String::from);
        let options = || call["options"].as_object().cloned();
        Some(match call["call"].as_str()? {
            "notifications.create" => Self::Notify {
                id: text("id")?,
                options: options()?,
            },
            "notifications.update" => Self::ChangeNotice {
                id: text("id")?,
                options: options()?,
            },
            "notifications.clear" => Self::ClearNotice { id: text("id")? },
            "notifications.getAll" => Self::Notices,
            "notifications.getPermissionLevel" => Self::MayNotify,
            "events" => Self::Events,
            "offscreen.createDocument" => Self::OpenDocument { url: text("url")? },
            "offscreen.closeDocument" => Self::CloseDocument,
            "offscreen.hasDocument" => Self::HasDocument,
            "contexts" => Self::Contexts,
            _ => return None,
        })
    }
}

impl Call {
    /// What the manifest has to have for it.
    fn permission(&self) -> Option<&'static str> {
        match self {
            Self::Notify { .. }
            | Self::ChangeNotice { .. }
            | Self::ClearNotice { .. }
            | Self::Notices
            | Self::MayNotify
            | Self::Events => Some("notifications"),
            Self::OpenDocument { .. } | Self::CloseDocument | Self::HasDocument => {
                Some("offscreen")
            }
            Self::Contexts => None,
        }
    }
}

/// WebKit does not know these permissions, so they are only in the manifest.
fn asks_for(context: &WKWebExtensionContext, permission: &str) -> bool {
    let manifest = unsafe { context.webExtension().manifest() };
    let permissions = manifest.objectForKey(ns_string!("permissions"));
    let permissions = permissions.and_then(|all| all.downcast::<NSArray>().ok());
    permissions.is_some_and(|all| all.containsObject(&NSString::from_str(permission)))
}

/// How `bridge.js` reads an answer.
pub fn write(answer: Answer) -> String {
    match answer {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error }),
    }
    .to_string()
}

impl Browser {
    /// A message for an app. `Err` when the app is another one, which nobody finds here.
    pub fn answer_extension(
        &self,
        context: &WKWebExtensionContext,
        app: Option<String>,
        message: &str,
        reply: Reply,
    ) -> Result<(), &'static str> {
        let id = self
            .extension_of(context)
            .filter(|_| app.as_deref() == Some(APP));
        let id: Id = id.ok_or(NO_APP)?;
        let call = Call::parse(message).ok_or(NO_CALL)?;
        // `bridge.js` looks too, but an extension can send the message on its own.
        if let Some(permission) = call.permission()
            && !asks_for(context, permission)
        {
            return Err(NO_PERMISSION);
        }
        match call {
            Call::Notify { id: name, options } => {
                self.notify(&id, name, options);
                reply(Ok(Value::Null));
            }
            Call::ChangeNotice { id: name, options } => {
                reply(Ok(self.change_notice(&id, &name, options).into()));
            }
            Call::ClearNotice { id: name } => {
                reply(Ok(self.end_notice(&id, &name, false).into()));
            }
            Call::Notices => reply(Ok(self.notices_of(&id))),
            Call::MayNotify => self.may_notify(move |yes| {
                reply(Ok(if yes { "granted" } else { "denied" }.into()));
            }),
            Call::Events => reply(Ok(self.take_notice_events(&id))),
            Call::OpenDocument { url } => self.open_document(&id, &url, reply),
            Call::CloseDocument => reply(self.close_document(&id)),
            Call::HasDocument => reply(Ok(self.document_of(&id).is_some().into())),
            Call::Contexts => reply(Ok(self.contexts_of(&id))),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_script_sends() {
        let sent =
            json!({ "call": "notifications.create", "id": "a", "options": { "title": "b" } });
        let options = Options::from_iter([("title".into(), "b".into())]);
        let id = String::from("a");
        assert_eq!(
            Call::parse(&sent.to_string()),
            Some(Call::Notify { id, options })
        );
        assert_eq!(
            Call::parse(r#"{ "call": "contexts" }"#),
            Some(Call::Contexts)
        );
        for bad in [
            "",
            "3",
            r#"{ "call": "dance" }"#,
            r#"{ "call": "notifications.create", "id": 3, "options": {} }"#,
            r#"{ "call": "notifications.create", "id": "a", "options": [] }"#,
            r#"{ "call": "offscreen.createDocument" }"#,
        ] {
            assert_eq!(Call::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_script_can_read_an_answer() {
        assert_eq!(write(Ok(true.into())), r#"{"value":true}"#);
        assert_eq!(write(Err("no".into())), r#"{"error":"no"}"#);
    }
}
