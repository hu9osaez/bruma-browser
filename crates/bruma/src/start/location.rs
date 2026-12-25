//! Where this Mac is, asked to the system once and only when the person presses the button for it.

use std::cell::{Cell, OnceCell};
use std::ptr;

use objc2::encode::{Encode, Encoding};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::*;

/// Of the system, in degrees.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

// SAFETY: the same as `CLLocationCoordinate2D`.
unsafe impl Encode for Place {
    const ENCODING: Encoding =
        Encoding::Struct("CLLocationCoordinate2D", &[f64::ENCODING, f64::ENCODING]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    /// The person, or whoever takes care of this Mac, said no.
    Forbidden,
    Unknown,
}

/// The weather is the same for the whole city, and to know more takes longer.
const METERS: f64 = 3000.0;
/// Of `CLAuthorizationStatus`.
const NOT_ASKED: i32 = 0;
const FORBIDDEN: [i32; 2] = [1, 2];

type Answer = Box<dyn Fn(Result<Place, Refusal>)>;

pub struct Ivars {
    /// The `CLLocationManager`.
    manager: OnceCell<Retained<AnyObject>>,
    answer: Answer,
    is_asking: Cell<bool>,
}

define_class!(
    /// Nobody waits for the answer once it is dropped.
    // SAFETY: NSObject has no subclassing requirements, and `Finder` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Finder;

    unsafe impl NSObjectProtocol for Finder {}

    /// `CLLocationManagerDelegate`.
    impl Finder {
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn found(&self, _manager: &AnyObject, places: &NSArray<AnyObject>) {
            let place = places.lastObject();
            // SAFETY: the array has objects of `CLLocation`.
            let place: Option<Place> = place.map(|place| unsafe { msg_send![&place, coordinate] });
            self.say(place.ok_or(Refusal::Unknown));
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn failed(&self, _manager: &AnyObject, _error: &NSError) {
            let is_forbidden = FORBIDDEN.contains(&self.status());
            self.say(Err(if is_forbidden {
                Refusal::Forbidden
            } else {
                Refusal::Unknown
            }));
        }

        /// The system calls it as soon as there is a manager, and again when the person answers.
        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn permission_changed(&self, _manager: &AnyObject) {
            self.go_on();
        }
    }
);

impl Finder {
    /// `answer` gets it once. The system may ask the person for permission first.
    pub fn new(
        mtm: MainThreadMarker,
        answer: impl Fn(Result<Place, Refusal>) + 'static,
    ) -> Option<Retained<Self>> {
        // Almost nobody needs it, so it is not there from the start.
        let framework = ns_string!("/System/Library/Frameworks/CoreLocation.framework");
        // SAFETY: it is a framework of the system, which runs nothing of anybody else.
        let is_there =
            NSBundle::bundleWithPath(framework).is_some_and(|bundle| unsafe { bundle.load() });
        let kind = AnyClass::get(c"CLLocationManager").filter(|_| is_there)?;
        let this = Self::alloc(mtm).set_ivars(Ivars {
            manager: OnceCell::new(),
            answer: Box::new(answer),
            is_asking: Cell::new(true),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: the types of the methods. The manager does not retain its delegate, which owns it.
        unsafe {
            let manager: Retained<AnyObject> = msg_send![kind, new];
            let _: () = msg_send![&manager, setDesiredAccuracy: METERS];
            let _ = this.ivars().manager.set(manager.clone());
            let _: () = msg_send![&manager, setDelegate: &*this];
        }
        Some(this)
    }

    fn status(&self) -> i32 {
        let manager = self.ivars().manager.get();
        // SAFETY: the method takes nothing and returns an `int`.
        manager.map_or(NOT_ASKED, |manager| unsafe {
            msg_send![manager, authorizationStatus]
        })
    }

    fn go_on(&self) {
        let Some(manager) = self.ivars().manager.get() else {
            return;
        };
        let status = self.status();
        if FORBIDDEN.contains(&status) {
            return self.say(Err(Refusal::Forbidden));
        }
        // SAFETY: both methods take nothing and return nothing.
        unsafe {
            if status == NOT_ASKED {
                let _: () = msg_send![manager, requestWhenInUseAuthorization];
            } else if self.ivars().is_asking.get() {
                let _: () = msg_send![manager, requestLocation];
            }
        }
    }

    fn say(&self, answer: Result<Place, Refusal>) {
        if self.ivars().is_asking.replace(false) {
            (self.ivars().answer)(answer);
        }
    }

    /// Before it is dropped, so that the system calls nobody.
    pub fn stop(&self) {
        self.ivars().is_asking.set(false);
        if let Some(manager) = self.ivars().manager.get() {
            let nobody: *const Self = ptr::null();
            // SAFETY: without a delegate the manager only stops.
            unsafe {
                let _: () = msg_send![manager, setDelegate: nobody];
                let _: () = msg_send![manager, stopUpdatingLocation];
            }
        }
    }
}
