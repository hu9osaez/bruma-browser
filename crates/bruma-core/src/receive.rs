//! Gets what is at an address, and gives up as soon as it is longer than what the one that asks can want.

use std::mem;
use std::sync::{Mutex, MutexGuard};

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::*;

struct Receiving {
    got: Mutex<Got>,
    most: usize,
    done: Box<dyn Fn(Result<Vec<u8>, String>) + Send + Sync>,
}

#[derive(Default)]
struct Got {
    data: Vec<u8>,
    /// Why Bruma stopped it, if it did.
    refused: Option<&'static str>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Receiver` does not implement `Drop`. The session calls it from
    // one queue, one call after another.
    #[unsafe(super(NSObject))]
    #[ivars = Receiving]
    struct Receiver;

    unsafe impl NSObjectProtocol for Receiver {}
    unsafe impl NSURLSessionDelegate for Receiver {}

    unsafe impl NSURLSessionTaskDelegate for Receiver {
        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn completed(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            error: Option<&NSError>,
        ) {
            let got = mem::take(&mut *self.got());
            (self.ivars().done)(match (got.refused, error) {
                (Some(why), _) => Err(why.into()),
                (None, Some(error)) => Err(error.localizedDescription().to_string()),
                (None, None) => Ok(got.data),
            });
        }
    }

    unsafe impl NSURLSessionDataDelegate for Receiver {
        #[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
        fn answered(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionDataTask,
            response: &NSURLResponse,
            go_on: &DynBlock<dyn Fn(NSURLSessionResponseDisposition)>,
        ) {
            let status = response
                .downcast_ref::<NSHTTPURLResponse>()
                .map(|response| response.statusCode());
            let is_long = usize::try_from(response.expectedContentLength())
                .is_ok_and(|length| length > self.ivars().most);
            let refused = match status {
                Some(200) => is_long.then_some(TOO_LONG),
                _ => Some("the server has no good answer"),
            };
            self.got().refused = refused;
            go_on.call((match refused {
                Some(_) => NSURLSessionResponseDisposition::Cancel,
                None => NSURLSessionResponseDisposition::Allow,
            },));
        }

        /// What comes compressed gets here as it is after, so its real length counts.
        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn received(&self, _session: &NSURLSession, task: &NSURLSessionDataTask, part: &NSData) {
            let mut got = self.got();
            if got.refused.is_some() || part.length() > self.ivars().most - got.data.len() {
                *got = Got {
                    data: Vec::new(),
                    refused: Some(TOO_LONG),
                };
                return task.cancel();
            }
            got.data.extend(part.to_vec());
        }
    }
);

impl Receiver {
    fn got(&self) -> MutexGuard<'_, Got> {
        self.ivars().got.lock().expect("nobody panics with it")
    }
}

const TOO_LONG: &str = "the answer is too long";

/// Starts to get up to `most` bytes of `url`. `done` learns once, in the queue of `session`, what came with status 200, or why
/// nothing did.
pub fn get(
    session: &NSURLSession,
    url: &NSURL,
    most: usize,
    done: impl Fn(Result<Vec<u8>, String>) + Send + Sync + 'static,
) -> Retained<NSURLSessionDataTask> {
    let receiver = Receiver::alloc().set_ivars(Receiving {
        got: Mutex::default(),
        most,
        done: Box::new(done),
    });
    // SAFETY: the signature of NSObject's initializer.
    let receiver: Retained<Receiver> = unsafe { msg_send![super(receiver), init] };
    let task = session.dataTaskWithURL(url);
    task.setDelegate(Some(ProtocolObject::from_ref(&*receiver)));
    task.resume();
    task
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// What `get` says of a server that sends `answer` and then goes on with `more` until nobody listens.
    fn ask(answer: String, more: &'static [u8]) -> Result<Vec<u8>, String> {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            let _ = to.read(&mut [0; 4096]);
            let _ = to.write_all(answer.as_bytes());
            while !more.is_empty() && to.write_all(more).is_ok() {}
        });
        let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        let session = NSURLSession::sessionWithConfiguration(&configuration);
        let (send, answer) = mpsc::channel();
        let url = NSURL::URLWithString(&NSString::from_str(&url)).unwrap();
        let _task = get(&session, &url, 1000, move |got| drop(send.send(got)));
        answer.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    #[test]
    fn an_answer_has_a_limit() {
        let start = |length: usize| format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
        assert_eq!(ask(start(4) + "hola", b""), Ok(b"hola".to_vec()));
        let most = "a".repeat(1000);
        assert_eq!(ask(start(1000) + &most, b""), Ok(most.into_bytes()));
        assert_eq!(ask(start(1001), &[b'a'; 512]), Err(TOO_LONG.into()));
        // One that does not say how long it is, and never ends.
        let endless = ask("HTTP/1.1 200 OK\r\n\r\n".into(), &[b'a'; 512]);
        assert_eq!(endless, Err(TOO_LONG.into()));
        let missing = ask("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n".into(), b"");
        assert!(missing.is_err());
    }
}
