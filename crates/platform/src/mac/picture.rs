//! A whole window painted once into memory of our own, and handed to a layer as it is. The setup window, its
//! card and the settings window are shown this way, each with its buttons on top.
//!
//! A view that paints itself in `drawRect:` was given buffers in graphics memory at every redraw on macOS 27.3
//! (checks app/68-guide-memory and 68-settings-memory). An image view holds such a picture three times over, 9.6 MB
//! each for the settings window at twice its size: the painted bitmap, the image made of it, and the copy Core
//! Animation makes because the pixels are not in the screen's order. Painted in the screen's order, the image goes
//! to the layer without a copy, and the context it was painted in is let go at once.

use std::cell::RefCell;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAccessibility, NSGraphicsContext, NSView};
use objc2_core_foundation::{CFRetained, CFType, CGPoint, CGRect, CGSize, Type};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage,
    CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSPoint, NSRect};

use super::draw::Canvas;
use super::scene::Scene;

define_class!(
    // SAFETY:
    // - NSView allows subclasses that override `hitTest:`, `wantsUpdateLayer` and `updateLayer`.
    // - `Backdrop` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniPicture"]
    #[ivars = RefCell<Option<CFRetained<CGImage>>>]
    pub(super) struct Backdrop;

    impl Backdrop {
        // Not there for the mouse: a press on the drawing moves the window, as one on its view does.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {
            self.hand_over();
        }
    }
);

impl Backdrop {
    pub(super) fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Backdrop> {
        let view = Backdrop::alloc(mtm).set_ivars(RefCell::new(None));
        // SAFETY: `initWithFrame:` is NSView's designated initialiser and takes a rectangle.
        let view: Retained<Backdrop> = unsafe { msg_send![super(view), initWithFrame: frame] };
        view.setWantsLayer(true);
        // A screen reader gets the words from the view around it.
        view.setAccessibilityElement(false);
        view
    }

    /// Shows this picture from the next time the window is drawn.
    pub(super) fn show(&self, picture: CFRetained<CGImage>) {
        self.ivars().replace(Some(picture));
        self.setNeedsDisplay(true);
    }

    /// Lets the picture go, the layer's too.
    pub(super) fn clear(&self) {
        self.ivars().replace(None);
        self.hand_over();
    }

    /// Gives the layer the picture there is now, or none.
    fn hand_over(&self) {
        let Some(layer) = self.backing() else {
            return;
        };
        let image = self.ivars().borrow();
        let object = image.as_deref().map(|image| {
            // SAFETY: a Core Graphics image is an object to the Objective-C runtime.
            unsafe { &*std::ptr::from_ref(image).cast::<AnyObject>() }
        });
        // SAFETY: `contents` is the layer's property; it takes an image as an object, or nil.
        let () = unsafe { msg_send![&*layer, setContents: object] };
    }

    fn backing(&self) -> Option<Retained<AnyObject>> {
        // SAFETY: `layer` is NSView's property: an object, or nil.
        unsafe { msg_send![self, layer] }
    }

    /// For a check: what the layer holds now, which is what the screen is given.
    pub(super) fn held(&self) -> Option<CFRetained<CGImage>> {
        self.displayIfNeeded();
        let layer = self.backing()?;
        // SAFETY: `contents` is the layer's property: an object, or nil.
        let contents: Option<Retained<AnyObject>> = unsafe { msg_send![&*layer, contents] };
        let contents = contents?;
        // SAFETY: a Core Graphics object is a Core Foundation one, and `contents` keeps it alive here.
        let object: &CFType = unsafe { &*Retained::as_ptr(&contents).cast::<CFType>() };
        object.downcast_ref::<CGImage>().map(|image| image.retain())
    }
}

/// For a check: the picture as plain bytes, red, green, blue and how solid each pixel is, row after row.
pub(super) fn bytes_of(image: &CGImage) -> Result<Vec<u8>, &'static str> {
    let (width, height) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let mut bytes = vec![0_u8; width * height * 4];
    // SAFETY: an immutable string exported by Core Graphics.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or("no colours")?;
    // SAFETY: the buffer holds `height` rows of `width` pixels of four bytes, as these values say, and it
    // outlives the context, which is dropped before the buffer is given back.
    let context = unsafe {
        CGBitmapContextCreate(
            bytes.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }
    .ok_or("no bitmap")?;
    let all = CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64));
    CGContext::draw_image(Some(&context), all, Some(image));
    drop(context);
    Ok(bytes)
}

/// The scene painted at `scale` pixels to the point, in the screen's own order of pixels.
pub(super) fn painted(
    mtm: MainThreadMarker,
    scene: Scene,
    scale: f64,
) -> Result<CFRetained<CGImage>, &'static str> {
    let pixels = |points: f64| (points * scale).ceil() as usize;
    let (width, height) = (pixels(scene.width), pixels(scene.height));
    // SAFETY: an immutable string exported by Core Graphics.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or("no colours")?;
    let order = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    // SAFETY: a null buffer makes Core Graphics allocate one of the size the other values describe, and a row
    // length of 0 makes it choose that too.
    let context = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            width,
            height,
            8,
            0,
            Some(&space),
            order,
        )
    }
    .ok_or("no bitmap")?;
    // The scene is laid out from the top, a context from the bottom.
    CGContext::translate_ctm(Some(&context), 0.0, height as f64);
    CGContext::scale_ctm(Some(&context), scale, -scale);
    autoreleasepool(|_| {
        let view = Canvas::new(mtm, scene);
        let graphics = NSGraphicsContext::graphicsContextWithCGContext_flipped(&context, true);
        view.displayRectIgnoringOpacity_inContext(view.bounds(), &graphics);
    });
    // Copy on write: the pixels are not copied, and the context goes when this returns.
    CGBitmapContextCreateImage(Some(&context)).ok_or("no image")
}
