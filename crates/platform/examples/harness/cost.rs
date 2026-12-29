//! What saving a clipboard costs the main thread: `own` is a program that copied something, `cost` reads it.

use std::cell::Cell;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace, NSImage, NSPasteboard,
    NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardType, NSPasteboardWriting,
};
use objc2_application_services::{Pasteboard, PasteboardFlavorFlags, PasteboardItemID};
use objc2_core_foundation::{CFArray, CFRetained, CFString};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSObject, NSObjectProtocol, NSSize, NSString,
};

use crate::drive::{board, board_name, number, say, value};
use crate::mac::pause;

const MB: usize = 1024 * 1024;

/// Bytes that do not compress to nothing.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

/// A picture the size of a phone photo, as a bitmap.
fn photo(width: isize, height: isize) -> Result<Retained<NSBitmapImageRep>, String> {
    // SAFETY: with no planes given the representation allocates its own, of the size the numbers describe.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width,
            height,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            width * 4,
            32,
        )
    }
    .ok_or("no bitmap")?;
    let len = usize::try_from(width * height * 4).map_err(|_| "too big")?;
    let data = rep.bitmapData();
    if data.is_null() {
        return Err("no bitmap data".to_owned());
    }
    // Smooth colour with a little grain, which compresses about as a photo does.
    let grain = noise(len);
    // SAFETY: the representation owns `len` bytes there: its height times the row length given above.
    let pixels = unsafe { std::slice::from_raw_parts_mut(data, len) };
    for (at, (pixel, grain)) in pixels.iter_mut().zip(grain).enumerate() {
        *pixel = if at % 4 == 3 {
            255
        } else {
            ((at / 4 % width.unsigned_abs()) / 16) as u8 ^ (grain & 7)
        };
    }
    Ok(rep)
}

struct Late {
    delay: Duration,
    bytes: usize,
    asked: Cell<u32>,
}

define_class!(
    // SAFETY:
    // - The superclass NSObject does not have any subclassing requirements.
    // - `SlowOwner` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniHarnessSlowOwner"]
    #[ivars = Late]
    struct SlowOwner;

    /// The informal protocol `NSPasteboardOwner`.
    impl SlowOwner {
        #[unsafe(method(pasteboard:provideDataForType:))]
        fn provide(&self, board: &NSPasteboard, data_type: &NSPasteboardType) {
            let late = self.ivars();
            late.asked.set(late.asked.get() + 1);
            std::thread::sleep(late.delay);
            let data = NSData::with_bytes(&noise(late.bytes));
            board.setData_forType(Some(&data), data_type);
            say(format!("asked for {data_type}"));
        }
    }

    unsafe impl NSObjectProtocol for SlowOwner {}

    // SAFETY: the method has the signature the protocol declares.
    unsafe impl NSPasteboardItemDataProvider for SlowOwner {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide_item(
            &self,
            _board: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            data_type: &NSPasteboardType,
        ) {
            let late = self.ivars();
            std::thread::sleep(late.delay);
            item.setData_forType(&NSData::with_bytes(&noise(late.bytes)), data_type);
            say(format!("asked for {data_type}"));
        }
    }
);

impl SlowOwner {
    /// The newer way to promise: the item asks, not the pasteboard.
    fn provider(&self) -> &ProtocolObject<dyn NSPasteboardItemDataProvider> {
        ProtocolObject::from_ref(self)
    }

    fn new(mtm: MainThreadMarker, delay: Duration, bytes: usize) -> Retained<SlowOwner> {
        let this = SlowOwner::alloc(mtm).set_ivars(Late {
            delay,
            bytes,
            asked: Cell::new(0),
        });
        // SAFETY: NSObject's `init` takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

/// `harness own --board <name> --what bytes|png|image|slow|provider|files [--mb N] [--delay-ms D]
/// [--formats N] [--items N] [--seconds S]`.
pub(crate) fn own(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    let pasteboard = board(board_name(args)?);
    let bytes = usize::try_from(number(args, "--mb", 1)?).map_err(|_| "--mb")? * MB;
    let delay = Duration::from_millis(number(args, "--delay-ms", 0)?);
    pasteboard.clearContents();
    let write = |object: Retained<ProtocolObject<dyn NSPasteboardWriting>>| {
        pasteboard.writeObjects(&NSArray::from_retained_slice(&[object]))
    };
    let mut slow = None;
    match value(args, "--what").unwrap_or("bytes") {
        "bytes" => {
            let item = NSPasteboardItem::new();
            item.setData_forType(
                &NSData::with_bytes(&noise(bytes)),
                &NSString::from_str("public.tiff"),
            );
            write(ProtocolObject::from_retained(item));
        }
        "png" => {
            let rep = photo(4032, 3024)?;
            let none = NSDictionary::<NSString, AnyObject>::new();
            // SAFETY: an empty dictionary of properties is valid for every file type.
            let png = unsafe {
                rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &none)
            }
            .ok_or("no PNG")?;
            say(format!("png of {} bytes", png.length()));
            let item = NSPasteboardItem::new();
            item.setData_forType(&png, &NSString::from_str("public.png"));
            write(ProtocolObject::from_retained(item));
        }
        // What many Mac apps do for "Copy image": hand over the image object.
        "image" => {
            let rep = photo(4032, 3024)?;
            let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(4032.0, 3024.0));
            image.addRepresentation(&rep);
            write(ProtocolObject::from_retained(image));
        }
        "slow" => {
            let owner = SlowOwner::new(mtm, delay, bytes);
            let object: &AnyObject = &owner;
            let types = NSArray::from_retained_slice(&[NSString::from_str("public.tiff")]);
            // SAFETY: the owner implements pasteboard:provideDataForType: and outlives the loop below.
            unsafe { pasteboard.addTypes_owner(&types, Some(object)) };
            slow = Some(owner);
        }
        // With --formats, several promised formats on one item, as an office app offers.
        "provider" => {
            let owner = SlowOwner::new(mtm, delay, bytes);
            let item = NSPasteboardItem::new();
            let formats: Vec<_> = (0..number(args, "--formats", 1)?)
                .map(|n| match n {
                    0 => NSString::from_str("public.tiff"),
                    n => NSString::from_str(&format!("dev.dhvani.test.format{n}")),
                })
                .collect();
            let types = NSArray::from_retained_slice(&formats);
            item.setDataProvider_forTypes(owner.provider(), &types);
            write(ProtocolObject::from_retained(item));
            slow = Some(owner);
        }
        // As when many files are copied: an item each, with its address and its name.
        "files" => {
            let items: Vec<_> = (0..number(args, "--items", 100)?)
                .map(|n| {
                    let item = NSPasteboardItem::new();
                    for (kind, holds) in [
                        ("public.file-url", format!("file:///tmp/file-{n}.txt")),
                        ("public.utf8-plain-text", format!("file-{n}.txt")),
                    ] {
                        item.setString_forType(
                            &NSString::from_str(&holds),
                            &NSString::from_str(kind),
                        );
                    }
                    ProtocolObject::from_retained(item)
                })
                .collect();
            pasteboard.writeObjects(&NSArray::from_retained_slice(&items));
        }
        other => return Err(format!("no such thing to own: {other}")),
    }
    say("owning");
    let until = Instant::now() + Duration::from_secs(number(args, "--seconds", 30)?);
    while Instant::now() < until {
        pause(0.02);
    }
    drop(slow);
    Ok(())
}

fn flag_words(flags: PasteboardFlavorFlags) -> String {
    let mut words = Vec::new();
    if flags.contains(PasteboardFlavorFlags::Promised) {
        words.push("promised");
    }
    if flags.contains(PasteboardFlavorFlags::SystemTranslated) {
        words.push("translated");
    }
    if flags.contains(PasteboardFlavorFlags::SenderTranslated) {
        words.push("sender-translated");
    }
    words.join("+")
}

/// Lists what the board offers with its flags, without reading any of it.
fn flavors(name: &str) -> Result<Vec<(usize, String, String)>, String> {
    let mut raw: *mut Pasteboard = std::ptr::null_mut();
    let name = CFString::from_str(name);
    // SAFETY: the out pointer is a live local.
    let status = unsafe { Pasteboard::create(Some(&name), NonNull::from(&mut raw)) };
    let raw = NonNull::new(raw).ok_or(format!("PasteboardCreate: {status}"))?;
    // SAFETY: a "Create" function hands over one reference, which `CFRetained` releases.
    let pasteboard = unsafe { CFRetained::from_raw(raw) };
    // SAFETY: the reference is live, and the call takes nothing else.
    unsafe { pasteboard.synchronize() };
    let mut count = 0;
    // SAFETY: the out pointer is a live local.
    unsafe { pasteboard.item_count(NonNull::from(&mut count)) };
    let mut listed = Vec::new();
    for index in 1..=count {
        let mut item: PasteboardItemID = std::ptr::null_mut();
        // SAFETY: items are numbered from 1 to the count, and the out pointer is a live local.
        unsafe { pasteboard.item_identifier(index as isize, NonNull::from(&mut item)) };
        let mut types: *const CFArray = std::ptr::null();
        // SAFETY: `item` came from this pasteboard, and the out pointer is a live local.
        unsafe { pasteboard.copy_item_flavors(item, NonNull::from(&mut types)) };
        let Some(types) = NonNull::new(types.cast_mut()) else {
            continue;
        };
        // SAFETY: a "Copy" function hands over one reference; the array holds flavor type strings.
        let types: CFRetained<CFArray<CFString>> =
            unsafe { CFRetained::cast_unchecked(CFRetained::from_raw(types)) };
        for flavor in types.iter() {
            let mut flags = PasteboardFlavorFlags::empty();
            // SAFETY: `item` and `flavor` came from this pasteboard, and the out pointer is a live local.
            unsafe { pasteboard.item_flavor_flags(item, &flavor, NonNull::from(&mut flags)) };
            listed.push((index as usize, flavor.to_string(), flag_words(flags)));
        }
    }
    Ok(listed)
}

/// `harness cost --board <name>`: how long each step of saving and putting back takes here.
pub(crate) fn cost(args: &[String]) -> Result<(), String> {
    let name = board_name(args)?;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1000.0;
    let pasteboard = board(name);

    let started = Instant::now();
    let listed = flavors(name)?;
    say(format!("listing with flags: {:.1} ms", ms(started)));
    for (item, flavor, flags) in &listed {
        say(format!("  offers item {item} {flavor} {flags}"));
    }

    let started = Instant::now();
    let items = pasteboard.pasteboardItems().ok_or("no items")?;
    let mut kept = Vec::new();
    for item in items.iter() {
        let mut one = Vec::new();
        for data_type in item.types().iter() {
            let before = Instant::now();
            let data = item.dataForType(&data_type);
            let size = data.as_ref().map(|d| d.length());
            say(format!(
                "  read {data_type}: {size:?} bytes, {:.1} ms",
                ms(before)
            ));
            if let Some(data) = data {
                one.push((data_type, data));
            }
        }
        kept.push(one);
    }
    say(format!("reading all of it: {:.1} ms", ms(started)));

    // Putting it back, on another board so that this one stays for the next run.
    let other = board(&format!("{name}.back"));
    let started = Instant::now();
    other.clearContents();
    let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = kept
        .iter()
        .map(|one| {
            let item = NSPasteboardItem::new();
            for (data_type, data) in one {
                item.setData_forType(data, data_type);
            }
            ProtocolObject::from_retained(item)
        })
        .collect();
    if !items.is_empty() {
        other.writeObjects(&NSArray::from_retained_slice(&items));
    }
    say(format!("putting it back: {:.1} ms", ms(started)));
    other.clearContents();
    Ok(())
}
