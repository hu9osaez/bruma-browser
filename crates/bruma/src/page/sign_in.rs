//! Sites that ask for a name and a password in a window of the browser, as a router does.

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, Message};
use objc2_app_kit::{
    NSSecureTextField, NSStackView, NSTextField, NSUserInterfaceLayoutOrientation,
};
use objc2_foundation::*;
use objc2_web_kit::WKWebView;

use crate::browser::Browser;
use crate::page::dialogs::Question;

pub type Answer = DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>;

impl Browser {
    pub fn answer_challenge(
        &self,
        page: &WKWebView,
        challenge: &NSURLAuthenticationChallenge,
        answer: &Answer,
    ) {
        let space = challenge.protectionSpace();
        if !asks_for_password(&space) {
            // Certificates.
            let as_always = NSURLSessionAuthChallengeDisposition::PerformDefaultHandling;
            return match self.credential_for(page, &space) {
                Some(credential) => answer.call((
                    NSURLSessionAuthChallengeDisposition::UseCredential,
                    Retained::as_ptr(&credential).cast_mut(),
                )),
                None => answer.call((as_always, std::ptr::null_mut())),
            };
        }
        let answer = answer.copy();
        let reply = move |credential: Option<Retained<NSURLCredential>>| match credential {
            Some(credential) => answer.call((
                NSURLSessionAuthChallengeDisposition::UseCredential,
                Retained::as_ptr(&credential).cast_mut(),
            )),
            None => answer.call((
                NSURLSessionAuthChallengeDisposition::RejectProtectionSpace,
                std::ptr::null_mut(),
            )),
        };
        if self.is_stopped(page) {
            return reply(None);
        }
        let (challenge, asking) = (challenge.retain(), page.retain());
        self.when_in_front(page, move |this, can| {
            if can && !this.is_stopped(&asking) {
                this.ask_for_password(&asking, &challenge, reply);
            } else {
                reply(None);
            }
        });
    }

    fn ask_for_password(
        &self,
        page: &WKWebView,
        challenge: &NSURLAuthenticationChallenge,
        reply: impl Fn(Option<Retained<NSURLCredential>>) + 'static,
    ) {
        let space = challenge.protectionSpace();
        let (user, password) = (
            NSTextField::textFieldWithString(ns_string!(""), self.mtm()),
            NSSecureTextField::new(self.mtm()),
        );
        user.setPlaceholderString(Some(&say!("sign_in.user")));
        password.setPlaceholderString(Some(&say!("sign_in.password")));
        let fields = NSStackView::new(self.mtm());
        fields.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        for field in [&*user, &*password] {
            field
                .widthAnchor()
                .constraintEqualToConstant(230.0)
                .setActive(true);
            fields.addArrangedSubview(field);
        }
        fields.setFrameSize(fields.fittingSize());
        // SAFETY: both live in the same window.
        unsafe { user.setNextKeyView(Some(&password)) };
        let was_wrong = challenge.previousFailureCount() > 0;
        let is_safe = space.receivesCredentialSecurely();
        let detail = [(was_wrong, "sign_in.wrong"), (!is_safe, "sign_in.not_safe")];
        let detail = detail.iter().filter(|(is_so, _)| *is_so);
        let detail: Vec<_> = detail.map(|(_, text)| t!(*text)).collect();
        let question = Question {
            title: t!("sign_in.title", host = space.host()).into(),
            detail: &NSString::from_str(&detail.join(" ")),
            accept: &t!("sign_in.enter"),
            can_refuse: true,
            field: None,
        };
        let alert = self.new_alert(&question);
        alert.setAccessoryView(Some(&fields));
        alert.window().setInitialFirstResponder(Some(&user));
        if self.awake(page, |awake| awake.dialogs.next()) == Some(true) {
            alert.addButtonWithTitle(&say!("question.stop"));
        }
        let (this, asking) = (self.retain(), page.retain());
        self.show_for_page(&alert, move |button| {
            if button == Some(2) {
                this.awake(&asking, |awake| awake.dialogs.stop());
            }
            reply((button == Some(0)).then(|| {
                NSURLCredential::credentialWithUser_password_persistence(
                    &user.stringValue(),
                    &password.stringValue(),
                    NSURLCredentialPersistence::ForSession,
                )
            }));
        });
    }
}

fn asks_for_password(space: &NSURLProtectionSpace) -> bool {
    let method = space.authenticationMethod();
    // SAFETY: constants of the system.
    let with_password = unsafe {
        [
            NSURLAuthenticationMethodHTTPBasic,
            NSURLAuthenticationMethodHTTPDigest,
            NSURLAuthenticationMethodNTLM,
        ]
    };
    !space.isProxy() && with_password.iter().any(|one| method.isEqualToString(one))
}
