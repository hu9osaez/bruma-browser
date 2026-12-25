//! Why a page or a download failed, in the language of Bruma. The system says it in its own, which can be another one.

use std::borrow::Cow;

use objc2_foundation::*;

use bruma_core::language::Language;

pub fn reason(error: &NSError) -> String {
    let domain = error.domain().to_string();
    let is_of_the_network = domain == "NSURLErrorDomain";
    if let Some(known) = known(error.code()).filter(|_| is_of_the_network) {
        return known.into();
    }
    let system = is_of_the_network.then(|| of_the_system(error.code()));
    system
        .flatten()
        .unwrap_or_else(|| t!("error.other", domain = domain, code = error.code()).into())
}

/// The ones that a person finds.
fn known(code: NSInteger) -> Option<Cow<'static, str>> {
    #[expect(non_upper_case_globals, reason = "they are the names of the system")]
    Some(match code {
        NSURLErrorNotConnectedToInternet => t!("error.offline"),
        NSURLErrorNetworkConnectionLost => t!("error.cut"),
        NSURLErrorTimedOut => t!("error.slow"),
        NSURLErrorCannotFindHost | NSURLErrorDNSLookupFailed => t!("error.no_server"),
        NSURLErrorCannotConnectToHost => t!("error.refused"),
        NSURLErrorHTTPTooManyRedirects => t!("error.redirects"),
        NSURLErrorBadURL | NSURLErrorUnsupportedURL => t!("error.bad_address"),
        NSURLErrorBadServerResponse
        | NSURLErrorZeroByteResource
        | NSURLErrorCannotDecodeRawData
        | NSURLErrorCannotDecodeContentData
        | NSURLErrorCannotParseResponse => t!("error.bad_answer"),
        NSURLErrorSecureConnectionFailed => t!("error.not_secure"),
        NSURLErrorServerCertificateHasBadDate
        | NSURLErrorServerCertificateUntrusted
        | NSURLErrorServerCertificateHasUnknownRoot
        | NSURLErrorServerCertificateNotYetValid => t!("error.certificate"),
        NSURLErrorClientCertificateRejected | NSURLErrorClientCertificateRequired => {
            t!("error.own_certificate")
        }
        NSURLErrorFileDoesNotExist => t!("error.no_file"),
        NSURLErrorFileIsDirectory => t!("error.is_folder"),
        NSURLErrorNoPermissionsToReadFile => t!("error.no_permission"),
        _ => return None,
    })
}

/// The text that macOS has for the others, in the language of Bruma.
fn of_the_system(code: NSInteger) -> Option<String> {
    let bundle = NSBundle::bundleWithIdentifier(ns_string!("com.apple.CFNetwork"))?;
    let key = NSString::from_str(&format!("Err{code}"));
    let language = NSString::from_str(Language::now().code());
    let text = bundle.localizedStringForKey_value_table_localizations(
        &key,
        None,
        Some(ns_string!("Localizable")),
        &NSArray::from_slice(&[&*language]),
    );
    (text != key).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(domain: &NSString, code: NSInteger) -> String {
        reason(&NSError::new(code, domain))
    }

    #[test]
    fn an_error_is_said_in_the_language_of_bruma() {
        let network = ns_string!("NSURLErrorDomain");
        assert_eq!(
            said(network, NSURLErrorCannotFindHost),
            "No se encontró ningún servidor con ese nombre."
        );
        // One without words of its own has the ones of macOS.
        let other = said(network, NSURLErrorDataLengthExceedsMaximum);
        assert!(other.contains("recurso"), "{other}");
        // And the ones that nobody has a text for keep their number.
        let unknown = said(ns_string!("WebKitErrorDomain"), 101);
        assert!(unknown.contains("WebKitErrorDomain 101"), "{unknown}");
    }
}
