//! The icon of Bruma as the Dock and the Finder show it. The one that AppKit gives for the app has no edge and no shadow,
//! and gets lost on a ground of its own color.

use objc2::rc::Retained;
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_foundation::NSBundle;

pub fn icon() -> Retained<NSImage> {
    NSWorkspace::sharedWorkspace().iconForFile(&NSBundle::mainBundle().bundlePath())
}
