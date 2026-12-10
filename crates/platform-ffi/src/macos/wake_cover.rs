//! Snapshots of service pages, shown over a page that loads again after hibernation so the
//! account looks as it was the moment it is opened, until the page is ready (see the host's
//! `wake_cover`).
//!
//! The snapshot is taken by the web process, which paints the page itself, so a hidden view
//! is captured too. It is kept as JPEG: a few hundred kilobytes per account instead of the
//! tens of megabytes of the bitmap.

use std::cell::Cell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSImageScaling,
    NSImageView,
};
use objc2_foundation::{NSData, NSDictionary, NSError, NSString};
use objc2_web_kit::WKWebView;
use tauri::webview::PlatformWebview;

/// Tag of the cover view, to find it among the webview's subviews.
const COVER_TAG: isize = 0x0A7C_04E5;

/// Asks the web process for a snapshot of `webview`'s page; `done` gets it as JPEG, or None if
/// there is none (no page yet, a closed view). Call it through `Webview::with_webview`, which
/// runs on the main thread; `done` runs there too, once.
pub fn capture_snapshot(webview: &PlatformWebview, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
    let inner: *const WKWebView = webview.inner().cast();
    let done = Cell::new(Some(done));
    let handler = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
        // SAFETY: WebKit passes a valid image or null, alive for the duration of the call.
        let jpeg = unsafe { image.as_ref() }.and_then(jpeg_of);
        if let Some(done) = done.take() {
            done(jpeg);
        }
    });
    // SAFETY: `inner()` is the `WKWebView` Tauri built for this webview, alive while `webview`
    // is borrowed, on the main thread `with_webview` runs this on. No configuration means the
    // whole visible page; WebKit copies the block and calls it once on the main thread.
    unsafe { (*inner).takeSnapshotWithConfiguration_completionHandler(None, &handler) };
}

/// The image as JPEG with the encoder's default quality.
fn jpeg_of(image: &NSImage) -> Option<Vec<u8>> {
    let tiff = image.TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::imageRepWithData(&tiff)?;
    let properties: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
    // SAFETY: an empty dictionary is a valid property list of any key and value type.
    let jpeg = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &properties)
    }?;
    Some(jpeg.to_vec())
}

/// Covers `webview` with the image `jpeg`, stretched over its whole area; false if the image
/// cannot be read. Call it through `Webview::with_webview`, which runs on the main thread.
pub fn cover_view(webview: &PlatformWebview, jpeg: &[u8]) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let inner: *const WKWebView = webview.inner().cast();
    // SAFETY: `inner()` is the `WKWebView` Tauri built for this webview, alive while `webview`
    // is borrowed.
    let view = unsafe { &*inner };
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(jpeg)) else {
        return false;
    };
    uncover(view);
    let cover: Retained<NSImageView> = NSImageView::imageViewWithImage(&image, mtm);
    cover.setImageScaling(NSImageScaling::ScaleAxesIndependently);
    cover.setTag(COVER_TAG);
    cover.setFrame(view.bounds());
    cover.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    view.addSubview(&cover);
    true
}

/// Removes the cover of `webview`, if it has one. Call it through `Webview::with_webview`,
/// which runs on the main thread.
pub fn uncover_view(webview: &PlatformWebview) {
    let inner: *const WKWebView = webview.inner().cast();
    // SAFETY: `inner()` is the `WKWebView` Tauri built for this webview, alive while `webview`
    // is borrowed, on the main thread `with_webview` runs this on.
    uncover(unsafe { &*inner });
}

fn uncover(view: &WKWebView) {
    for subview in &view.subviews() {
        if subview.tag() == COVER_TAG {
            subview.removeFromSuperview();
        }
    }
}
