//! A page of Bruma with only its title.

use objc2::MainThreadMarker;
use objc2_app_kit::NSView;

use bruma_core::address::inner::Inner;

use super::InnerPage;
use crate::ui::layout::Layout;

pub struct Plain(Layout);

impl Plain {
    pub fn new(inner: Inner, mtm: MainThreadMarker) -> Self {
        Self(Layout::new(inner.title(), &[], mtm))
    }
}

impl InnerPage for Plain {
    fn view(&self) -> &NSView {
        self.0.view()
    }
}
