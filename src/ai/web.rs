//! Web requests through macOS, so that they use the Mac's proxy settings and certificates. Dropping a response cancels it.

use anyhow::{Result, bail};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::{AnyObject, ProtocolObject}};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSObject, NSObjectProtocol, NSString, NSURL, NSURLRequest, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
    NSURLSessionDataDelegate, NSURLSessionDataTask, NSURLSessionDelegate, NSURLSessionResponseDisposition, NSURLSessionTask, NSURLSessionTaskDelegate,
};
use std::{
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

/// What comes before the data.
struct Head {
    status: u16,
    content_type: String,
    /// The address after redirects.
    address: String,
    headers: Vec<(String, String)>,
}

enum Message {
    Start(Head),
    Data(Vec<u8>),
    End(Option<String>),
}

struct Ivars {
    sender: Sender<Message>,
    /// A request with a key must not follow a redirect to another site.
    follows_redirects: bool,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the sender may be used from the session's own queue.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}
    unsafe impl NSURLSessionDelegate for Listener {}

    unsafe impl NSURLSessionTaskDelegate for Listener {
        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn completed(&self, _: &NSURLSession, _: &NSURLSessionTask, error: Option<&NSError>) {
            let _ = self.ivars().sender.send(Message::End(error.map(|error| error.localizedDescription().to_string())));
        }

        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirected(&self, _: &NSURLSession, _: &NSURLSessionTask, _: &NSHTTPURLResponse, request: &NSURLRequest, answer: &block2::DynBlock<dyn Fn(*mut NSURLRequest)>) {
            let next = if self.ivars().follows_redirects { (request as *const NSURLRequest).cast_mut() } else { std::ptr::null_mut() };
            answer.call((next,));
        }
    }

    unsafe impl NSURLSessionDataDelegate for Listener {
        #[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
        fn started(&self, _: &NSURLSession, _: &NSURLSessionDataTask, response: &NSURLResponse, answer: &block2::DynBlock<dyn Fn(NSURLSessionResponseDisposition)>) {
            let http = response.downcast_ref::<NSHTTPURLResponse>();
            let status = http.map_or(0, |response| response.statusCode() as u16);
            let content_type = response.MIMEType().map(|kind| kind.to_string()).unwrap_or_default();
            let address = response.URL().and_then(|url| url.absoluteString()).map(|url| url.to_string()).unwrap_or_default();
            let words = |value: &AnyObject| value.downcast_ref::<NSString>().map(NSString::to_string);
            let headers = http.map(|response| response.allHeaderFields()).map(|fields| {
                let (names, values) = fields.to_vecs();
                names.iter().zip(&values).filter_map(|(name, value)| Some((words(name)?, words(value)?))).collect()
            });
            let _ = self.ivars().sender.send(Message::Start(Head { status, content_type, address, headers: headers.unwrap_or_default() }));
            answer.call((NSURLSessionResponseDisposition::Allow,));
        }

        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn received(&self, _: &NSURLSession, _: &NSURLSessionDataTask, data: &NSData) {
            let _ = self.ivars().sender.send(Message::Data(data.to_vec()));
        }
    }
);

pub struct Request<'a> {
    pub address: &'a str,
    pub headers: Vec<(&'a str, String)>,
    /// With a body it is a POST, without one a GET.
    pub body: Option<Vec<u8>>,
    pub follows_redirects: bool,
    /// How long the server may be silent.
    pub patience: Duration,
}

pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub address: String,
    headers: Vec<(String, String)>,
    data: Receiver<Message>,
    cancel: Cancel,
}

/// Ends a request from any thread.
#[derive(Clone)]
pub struct Cancel(Retained<NSURLSession>);

// SAFETY: NSURLSession may be used from every thread.
unsafe impl Send for Cancel {}
unsafe impl Sync for Cancel {}

impl Cancel {
    pub fn cancel(&self) {
        self.0.invalidateAndCancel();
    }
}

/// A model may think for a long time before the next word.
pub const THINKING: Duration = Duration::from_secs(300);
/// Everything else should answer soon.
pub const SOON: Duration = Duration::from_secs(15);

/// Sends a request and waits for the start of the response. `started` gets the way to cancel it before that.
pub fn send(request: Request, started: impl FnOnce(Cancel)) -> Result<Response> {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(request.address)) else { bail!("{} is not an address.", request.address) };
    let native = NSMutableURLRequest::requestWithURL(&url);
    native.setTimeoutInterval(request.patience.as_secs_f64());
    // Without these, macOS adds the build of the app, its own version and the languages of the person.
    let plain = [("User-Agent", "Commonplace".to_string()), ("Accept-Language", "*".to_string())];
    for (name, value) in plain.iter().chain(&request.headers) {
        native.setValue_forHTTPHeaderField(Some(&NSString::from_str(value)), &NSString::from_str(name));
    }
    if let Some(body) = &request.body {
        native.setHTTPMethod(&NSString::from_str("POST"));
        native.setHTTPBody(Some(&NSData::with_bytes(body)));
    }
    let (sender, data) = channel();
    let listener = Listener::alloc().set_ivars(Ivars { sender, follows_redirects: request.follows_redirects });
    // SAFETY: This is the designated initializer of NSObject.
    let listener: Retained<Listener> = unsafe { msg_send![super(listener), init] };
    // An ephemeral session keeps no cookies and writes nothing to the disk.
    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    configuration.setTimeoutIntervalForRequest(request.patience.as_secs_f64());
    // SAFETY: Without a queue, the session calls the listener on a queue of its own, one call after another.
    let session = unsafe { NSURLSession::sessionWithConfiguration_delegate_delegateQueue(&configuration, Some(ProtocolObject::from_ref(&*listener)), None) };
    let cancel = Cancel(session.clone());
    // The task comes first. An answer that is stopped already cancels the session at once, and a task made after that never ends.
    let task = session.dataTaskWithRequest(&native);
    started(cancel.clone());
    task.resume();
    match data.recv() {
        Ok(Message::Start(Head { status, content_type, address, headers })) => Ok(Response { status, content_type, address, headers, data, cancel }),
        Ok(Message::End(Some(error))) => {
            cancel.cancel();
            bail!("{error}")
        }
        _ => bail!("The server sent no answer."),
    }
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    /// The next piece, or none at the end.
    pub(super) fn next_chunk(&mut self) -> Result<Option<Vec<u8>>> {
        match self.data.recv() {
            Ok(Message::Data(data)) => Ok(Some(data)),
            Ok(Message::End(Some(error))) => bail!("{error}"),
            _ => Ok(None),
        }
    }

    /// Everything, up to a limit.
    pub fn all(mut self, limit: usize) -> Result<Vec<u8>> {
        let mut all = vec![];
        while let Some(data) = self.next_chunk()? {
            all.extend(data);
            if all.len() > limit {
                bail!("The response is larger than {} MB.", limit / 1024 / 1024);
            }
        }
        Ok(all)
    }
}

impl Drop for Response {
    fn drop(&mut self) {
        // A session keeps its listener alive until it is told to end.
        self.cancel.cancel();
    }
}
