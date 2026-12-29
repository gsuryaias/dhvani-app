//! How a Mac's microphone is connected, and whether the laptop's lid is shut. cpal cannot say (its description
//! only recognises aggregate devices), so Core Audio and the I/O registry are asked directly. These calls read
//! properties and open nothing.

use std::ffi::{c_char, c_void};
use std::mem::size_of;
use std::ptr::{NonNull, null};

use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectPropertyScope, AudioObjectPropertySelector, kAudioDevicePropertyDataSource,
    kAudioDevicePropertyTransportType, kAudioDeviceTransportTypeAggregate,
    kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE,
    kAudioDeviceTransportTypeBuiltIn, kAudioDeviceTransportTypeContinuityCaptureWired,
    kAudioDeviceTransportTypeContinuityCaptureWireless, kAudioDeviceTransportTypeUSB,
    kAudioDeviceTransportTypeVirtual, kAudioHardwarePropertyTranslateUIDToDevice,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyScopeInput, kAudioObjectSystemObject, kAudioObjectUnknown,
};
use objc2_core_foundation::{CFBoolean, CFMutableDictionary, CFRetained, CFString, CFType};

use crate::device::Transport;

/// The transport of the device with this Core Audio UID, `Other` when it cannot be asked.
pub(crate) fn transport(uid: &str) -> Transport {
    let Some(device) = device_of(uid) else {
        return Transport::Other;
    };
    let mut kind: u32 = 0;
    if !get_global(device, kAudioDevicePropertyTransportType, None, &mut kind) {
        return Transport::Other;
    }
    if kind == kAudioDeviceTransportTypeBuiltIn {
        Transport::BuiltIn
    } else if kind == kAudioDeviceTransportTypeBluetooth
        || kind == kAudioDeviceTransportTypeBluetoothLE
    {
        Transport::Bluetooth
    } else if kind == kAudioDeviceTransportTypeContinuityCaptureWired
        || kind == kAudioDeviceTransportTypeContinuityCaptureWireless
    {
        Transport::Phone
    } else if kind == kAudioDeviceTransportTypeUSB {
        Transport::Usb
    } else if kind == kAudioDeviceTransportTypeVirtual {
        Transport::Virtual
    } else if kind == kAudioDeviceTransportTypeAggregate {
        Transport::Aggregate
    } else {
        Transport::Other
    }
}

/// Whether this built-in input is the Mac's own microphone, not one in the headphone socket, which works with
/// the lid shut too. False when it cannot be told.
pub(crate) fn is_own_microphone(uid: &str) -> bool {
    if uid == "BuiltInMicrophoneDevice" {
        return true;
    }
    let mut source: u32 = 0;
    device_of(uid).is_some_and(|device| {
        get(
            device,
            kAudioDevicePropertyDataSource,
            kAudioObjectPropertyScopeInput,
            None,
            &mut source,
        ) && source == u32::from_be_bytes(*b"imic")
    })
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    // IOKitLib.h. None of the crates used here has them. A port of 0 is the default one.
    fn IOServiceMatching(name: *const c_char) -> *mut CFMutableDictionary;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut CFMutableDictionary) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;
    fn IOObjectRelease(object: u32) -> i32;
}

/// Whether the laptop's lid is shut. None: this Mac has no lid, or did not say.
pub(crate) fn lid_closed() -> Option<bool> {
    // SAFETY: IOKitLib.h: a C string goes in; a dictionary with one reference, or null, comes out.
    let matching = unsafe { IOServiceMatching(c"IOPMrootDomain".as_ptr()) };
    if matching.is_null() {
        return None;
    }
    // SAFETY: the dictionary is the one just made, and this call takes over its reference.
    let root = unsafe { IOServiceGetMatchingService(0, matching) };
    if root == 0 {
        return None;
    }
    // `kAppleClamshellStateKey` of IOPM.h.
    let key = CFString::from_static_str("AppleClamshellState");
    // SAFETY: `root` is a live registry entry, the key a CFString, and a null allocator the default one.
    let value = unsafe { IORegistryEntryCreateCFProperty(root, &key, std::ptr::null(), 0) };
    // SAFETY: the reference `IOServiceGetMatchingService` returned is given back once.
    unsafe { IOObjectRelease(root) };
    // SAFETY: a "Create" function hands over one reference, which `CFRetained` releases.
    let value = unsafe { CFRetained::from_raw(NonNull::new(value)?) };
    value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
}

/// Core Audio's number for the device with this UID.
fn device_of(uid: &str) -> Option<AudioObjectID> {
    let uid = CFString::from_str(uid);
    // The property takes a pointer to the CFString pointer as its qualifier.
    let qualifier: *const CFString = &*uid;
    let mut device: AudioObjectID = kAudioObjectUnknown;
    let found = get_global(
        kAudioObjectSystemObject as AudioObjectID,
        kAudioHardwarePropertyTranslateUIDToDevice,
        Some(&qualifier),
        &mut device,
    );
    (found && device != kAudioObjectUnknown).then_some(device)
}

/// [`get`] in the global scope.
fn get_global<T: Copy>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    qualifier: Option<&*const CFString>,
    value: &mut T,
) -> bool {
    get(
        object,
        selector,
        kAudioObjectPropertyScopeGlobal,
        qualifier,
        value,
    )
}

/// Reads one fixed-size property of `object` into `value`. True when all of it arrived.
///
/// `T` is only used with plain integers here, so any bytes Core Audio writes are a valid value.
fn get<T: Copy>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
    qualifier: Option<&*const CFString>,
    value: &mut T,
) -> bool {
    let address = AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    };
    let (qualifier_size, qualifier_data) = match qualifier {
        Some(pointer) => (
            size_of::<*const CFString>() as u32,
            std::ptr::from_ref(pointer).cast::<c_void>(),
        ),
        None => (0, null()),
    };
    let mut size = size_of::<T>() as u32;
    // SAFETY: AudioObjectGetPropertyData reads `address` and the qualifier, and writes at most `size` bytes to
    // `value`, updating `size`. All pointers come from live references that outlast the call, `size` is the size
    // of `value`, and the CFString behind the qualifier is kept alive by the caller.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            qualifier_size,
            qualifier_data,
            NonNull::from(&mut size),
            NonNull::from(value).cast(),
        )
    };
    status == 0 && size == size_of::<T>() as u32
}
