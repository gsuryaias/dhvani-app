//! Paints a [`Scene`] with AppKit, on screen in a view or into a PNG, so that a picture of any state can be
//! looked at without screen-recording permission.

use std::cell::RefCell;
use std::path::Path;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAttributedStringNSExtendedStringDrawing, NSBezierPath, NSBitmapImageFileType,
    NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSFont, NSFontAttributeName,
    NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName,
    NSGraphicsContext, NSLineCapStyle, NSLineJoinStyle, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSShadow, NSStringDrawingOptions, NSView,
};
use objc2_core_graphics::CGContext;
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSMutableAttributedString, NSPoint, NSRect, NSSize, NSString,
};

use super::art::{Cmd, Shape};
use super::scene::{Font, Item, Measure, Rect, Ring, Scene, Weight};

/// A very tall box, for measuring text that may wrap to any number of lines.
const TALL: f64 = 10_000.0;

fn colour(rgb: u32, alpha: f64) -> Retained<NSColor> {
    let part = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), alpha)
}

fn ns_font(font: Font) -> Retained<NSFont> {
    // SAFETY: the weights are constant numbers exported by AppKit.
    let weight = unsafe {
        match font.weight {
            Weight::Regular => NSFontWeightRegular,
            Weight::Medium => NSFontWeightMedium,
            Weight::Semibold => NSFontWeightSemibold,
        }
    };
    if font.even_digits {
        NSFont::monospacedDigitSystemFontOfSize_weight(font.size, weight)
    } else {
        NSFont::systemFontOfSize_weight(font.size, weight)
    }
}

fn styled(text: &str, font: Font, rgb: u32) -> Retained<NSAttributedString> {
    let ns_font = ns_font(font);
    let ns_colour = colour(rgb, 1.0);
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineSpacing(font.spacing);
    // SAFETY: the three names are immutable strings exported by AppKit.
    let keys = unsafe {
        [
            NSFontAttributeName,
            NSForegroundColorAttributeName,
            NSParagraphStyleAttributeName,
        ]
    };
    let values: [&AnyObject; 3] = [&ns_font, &ns_colour, &paragraph];
    let attributes = NSDictionary::from_slices(&keys, &values);
    // SAFETY: the values are of the types these three attribute names ask for.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attributes),
        )
    }
}

fn joined(parts: &[(String, Font)], rgb: u32) -> Retained<NSMutableAttributedString> {
    let line = NSMutableAttributedString::new();
    for (text, font) in parts {
        line.appendAttributedString(&styled(text, *font, rgb));
    }
    line
}

fn layout_options() -> NSStringDrawingOptions {
    NSStringDrawingOptions::UsesLineFragmentOrigin | NSStringDrawingOptions::UsesFontLeading
}

/// Text sizes as AppKit lays them out, with whichever fonts the letters need.
pub(crate) struct SystemType;

impl Measure for SystemType {
    fn measure(&self, text: &str, font: Font, width: f64) -> (f64, f64) {
        let size = styled(text, font, 0).boundingRectWithSize_options_context(
            NSSize::new(width, TALL),
            layout_options(),
            None,
        );
        (size.size.width.ceil(), size.size.height.ceil())
    }
}

fn ns_rect(r: Rect) -> NSRect {
    NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.w, r.h))
}

fn rounded(r: Rect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(ns_rect(r), radius, radius)
}

fn paint_shape(shape: &Shape) {
    let path = NSBezierPath::bezierPath();
    path.setLineCapStyle(NSLineCapStyle::Round);
    path.setLineJoinStyle(NSLineJoinStyle::Round);
    let point = |p: super::art::Pt| NSPoint::new(p.0, p.1);
    for cmd in &shape.cmds {
        match *cmd {
            Cmd::Move(p) => path.moveToPoint(point(p)),
            Cmd::Line(p) => path.lineToPoint(point(p)),
            Cmd::Curve(a, b, end) => {
                path.curveToPoint_controlPoint1_controlPoint2(point(end), point(a), point(b));
            }
            Cmd::Close => path.closePath(),
        }
    }
    if let Some(fill) = shape.fill {
        colour(fill, 1.0).setFill();
        path.fill();
    }
    if let Some((stroke, width)) = shape.stroke {
        colour(stroke, 1.0).setStroke();
        path.setLineWidth(width);
        path.stroke();
    }
}

fn paint_panel(r: Rect, radius: f64, fill: Option<u32>, rings: &[Ring], shadow: bool) {
    let path = rounded(r, radius);
    if let Some(fill) = fill {
        NSGraphicsContext::saveGraphicsState_class();
        if shadow {
            let cast = NSShadow::new();
            // Shadow offsets count upwards, whatever the view's own direction.
            cast.setShadowOffset(NSSize::new(0.0, -12.0));
            cast.setShadowBlurRadius(26.0);
            cast.setShadowColor(Some(&colour(0x23_0c_08, 0.30)));
            cast.set();
        }
        colour(fill, 1.0).setFill();
        path.fill();
        NSGraphicsContext::restoreGraphicsState_class();
    }
    for ring in rings {
        let in_by = ring.inset + ring.width / 2.0;
        let inner = Rect {
            x: r.x + in_by,
            y: r.y + in_by,
            w: r.w - 2.0 * in_by,
            h: r.h - 2.0 * in_by,
        };
        let line = rounded(inner, (radius - in_by).max(0.0));
        line.setLineWidth(ring.width);
        colour(ring.colour, 1.0).setStroke();
        line.stroke();
    }
}

/// What is painted from here to the end of the layer is put down as one picture.
fn begin_layer(context: Option<&CGContext>) {
    // SAFETY: CGContextBeginTransparencyLayer takes a dictionary of options or null, and none is passed, so no
    // option can have a wrong type. The context is the current one, and each call is paired with an end.
    unsafe { CGContext::begin_transparency_layer(context, None) };
}

/// The shapes as one cut-out with one soft shadow, 3 down and 10 wide.
fn paint_shadowed(shapes: &[Shape]) {
    NSGraphicsContext::saveGraphicsState_class();
    let cast = NSShadow::new();
    // Shadow offsets count upwards, whatever the view's own direction.
    cast.setShadowOffset(NSSize::new(0.0, -3.0));
    cast.setShadowBlurRadius(10.0);
    cast.setShadowColor(Some(&colour(0x23_0c_08, 0.28)));
    cast.set();
    let context = NSGraphicsContext::currentContext().map(|current| current.CGContext());
    // In a transparency layer the shapes are one picture, so the shadow is that of their outline and none of
    // them casts one on the next.
    begin_layer(context.as_deref());
    shapes.iter().for_each(paint_shape);
    CGContext::end_transparency_layer(context.as_deref());
    NSGraphicsContext::restoreGraphicsState_class();
}

/// Paints the scene into the current graphics context, which counts y downwards.
fn paint(scene: &Scene) {
    for item in &scene.items {
        match item {
            Item::Panel {
                rect,
                radius,
                fill,
                rings,
                shadow,
            } => paint_panel(*rect, *radius, *fill, rings, *shadow),
            Item::Shapes(shapes) => shapes.iter().for_each(paint_shape),
            Item::Shadowed(shapes) => paint_shadowed(shapes),
            Item::Text {
                rect,
                text,
                font,
                colour,
            } => styled(text, *font, *colour).drawWithRect_options_context(
                ns_rect(*rect),
                layout_options(),
                None,
            ),
            Item::Line {
                rect,
                parts,
                colour,
            } => joined(parts, *colour).drawWithRect_options_context(
                ns_rect(*rect),
                layout_options(),
                None,
            ),
        }
    }
}

define_class!(
    // SAFETY:
    // - NSView allows subclasses that override `drawRect:` and `isFlipped`.
    // - `Canvas` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniCanvas"]
    #[ivars = RefCell<Scene>]
    pub(crate) struct Canvas;

    impl Canvas {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            paint(&self.ivars().borrow());
        }
    }
);

impl Canvas {
    pub(crate) fn new(mtm: MainThreadMarker, scene: Scene) -> Retained<Canvas> {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(scene.width, scene.height));
        let this = Canvas::alloc(mtm).set_ivars(RefCell::new(scene));
        // SAFETY: `initWithFrame:` is NSView's designated initialiser and takes a rectangle.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    pub(crate) fn show(&self, scene: Scene) {
        self.ivars().replace(scene);
        self.setNeedsDisplay(true);
    }
}

/// What a rendered picture holds, for a check to look at.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Pixels that are plainly blue. The design has none.
    pub blue: usize,
}

/// Whether there is something to see in the middle of this view. Asked by a check.
pub(crate) fn middle_shows(view: &NSView) -> bool {
    let bounds = view.bounds();
    let Some(bitmap) = view.bitmapImageRepForCachingDisplayInRect(bounds) else {
        return false;
    };
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &bitmap);
    bitmap
        .colorAtX_y(bitmap.pixelsWide() / 2, bitmap.pixelsHigh() / 2)
        .is_some_and(|colour| colour.alphaComponent() > 0.9)
}

fn blue_pixels(rgba: &[u8]) -> usize {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let (red, green, blue) = (u16::from(p[0]), u16::from(p[1]), u16::from(p[2]));
            p[3] > 128 && blue > red + 24 && blue > green + 8
        })
        .count()
}

fn measured(bitmap: &NSBitmapImageRep) -> Result<Picture, String> {
    let size = |n: isize| usize::try_from(n).map_err(|e| e.to_string());
    let (width, height) = (size(bitmap.pixelsWide())?, size(bitmap.pixelsHigh())?);
    let row = size(bitmap.bytesPerRow())?;
    let data = bitmap.bitmapData();
    if data.is_null() || row < width * 4 {
        return Err("no pixels".to_owned());
    }
    // SAFETY: AppKit's buffer for a meshed bitmap is `bytesPerRow` times `pixelsHigh` bytes long, and it lives
    // as long as the bitmap, which is borrowed here.
    let all = unsafe { std::slice::from_raw_parts(data, row * height) };
    Ok(Picture {
        width,
        height,
        blue: all
            .chunks_exact(row)
            .map(|r| blue_pixels(&r[..width * 4]))
            .sum(),
    })
}

/// The scene painted into memory of our own, at `scale` pixels to the point.
pub(crate) fn painted(
    mtm: MainThreadMarker,
    scene: Scene,
    scale: f64,
) -> Result<Retained<NSBitmapImageRep>, String> {
    let (width, height) = (scene.width, scene.height);
    let view = Canvas::new(mtm, scene);
    let pixels = |points: f64| (points * scale).ceil() as isize;
    // SAFETY: null planes make AppKit allocate the pixels, and the other values describe 8-bit RGBA.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            pixels(width),
            pixels(height),
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .ok_or("no bitmap")?;
    bitmap.setSize(NSSize::new(width, height));
    view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &bitmap);
    Ok(bitmap)
}

/// Writes the scene as a PNG at twice its size, as on a Retina screen.
pub(crate) fn render_png(
    mtm: MainThreadMarker,
    scene: Scene,
    to: &Path,
) -> Result<Picture, String> {
    let bitmap = painted(mtm, scene, 2.0)?;
    // SAFETY: an empty dictionary asks for no options, so no option has a wrong type.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .ok_or("no PNG")?;
    std::fs::write(to, png.to_vec()).map_err(|e| e.to_string())?;
    measured(&bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blue_is_told_from_the_designs_colours() {
        use crate::mac::art;
        let pixel = |rgb: u32| {
            let [_, r, g, b] = rgb.to_be_bytes();
            [r, g, b, 255]
        };
        for colour in [
            art::INK,
            art::MADDER,
            art::YELLOW,
            art::GREEN,
            art::COTTON,
            art::PAPER,
            art::BARK,
            art::MUTED,
            art::WHITE,
            art::CREAM,
            art::TILE,
            art::TRACK,
            art::RULE,
        ] {
            assert_eq!(blue_pixels(&pixel(colour)), 0, "{colour:06x}");
        }
        assert_eq!(blue_pixels(&pixel(0x3a6fd8)), 1);
    }
}
