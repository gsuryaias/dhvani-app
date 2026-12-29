//! Which microphone to use, and the list the app's menu shows. The choice is a plain function; looking at the
//! machine only reads properties, so it opens nothing and raises no permission question.

use std::fmt;

use cpal::traits::{DeviceTrait, HostTrait};
use dhvani_core::{MicChoice, MicError};

/// How a microphone is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    BuiltIn,
    Bluetooth,
    /// An iPhone used as the Mac's microphone.
    Phone,
    Usb,
    /// A program that acts as a microphone.
    Virtual,
    /// Several devices combined.
    Aggregate,
    /// A laptop's own microphone while the lid is shut: macOS still lists it, and the hardware has cut it off.
    LidClosed,
    Other,
}

impl Transport {
    /// Headsets and phones sound worse or start slowly, so `auto` avoids them.
    fn avoided(self) -> bool {
        matches!(self, Transport::Bluetooth | Transport::Phone)
    }

    pub fn label(self) -> &'static str {
        match self {
            Transport::BuiltIn => "built-in",
            Transport::Bluetooth => "Bluetooth",
            Transport::Phone => "iPhone",
            Transport::Usb => "USB",
            Transport::Virtual => "virtual",
            Transport::Aggregate => "aggregate",
            Transport::LidClosed => "built-in, lid closed",
            Transport::Other => "other",
        }
    }
}

/// One microphone as the menu lists it.
#[derive(Clone, PartialEq, Eq)]
pub struct Microphone {
    /// Stays the same when it is unplugged and plugged in again. Goes into [`MicChoice::Device`].
    pub id: String,
    /// For display. It can hold a person's name, so never log it.
    pub name: String,
    pub transport: Transport,
    pub is_default: bool,
}

/// Neither the name nor the id is printed: a Bluetooth id holds a hardware address, a name can hold a person's.
impl fmt::Debug for Microphone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Microphone")
            .field("transport", &self.transport)
            .field("is_default", &self.is_default)
            .finish_non_exhaustive()
    }
}

/// The microphone `choice` means among those present, or None when there is none.
///
/// `auto` is the system's default, but the built-in one when the default is a Bluetooth headset or a phone. A
/// chosen device that is not there is treated as `auto`, so that unplugging it does not stop dictation. A
/// built-in one behind a shut lid records silence: chosen, it counts as not there, and `auto` takes it only when
/// there is nothing else.
pub fn pick<'a>(present: &'a [Microphone], choice: &MicChoice) -> Option<&'a Microphone> {
    let shut = |mic: &Microphone| mic.transport == Transport::LidClosed;
    if let MicChoice::Device(id) = choice
        && let Some(found) = present.iter().find(|mic| mic.id == *id && !shut(mic))
    {
        return Some(found);
    }
    let built_in = present
        .iter()
        .find(|mic| mic.transport == Transport::BuiltIn);
    let lid_shut = present.iter().any(shut);
    match present.iter().find(|mic| mic.is_default && !shut(mic)) {
        Some(default) if default.transport.avoided() => built_in.or(Some(default)),
        Some(default) => Some(default),
        None => built_in
            // With the lid shut, a real microphone before a program that acts as one.
            .or_else(|| {
                present.iter().find(|mic| {
                    lid_shut && matches!(mic.transport, Transport::Usb | Transport::Other)
                })
            })
            .or_else(|| {
                present
                    .iter()
                    .find(|mic| !mic.transport.avoided() && !shut(mic))
            })
            .or_else(|| present.iter().find(|mic| !shut(mic)))
            .or_else(|| present.first()),
    }
}

/// The microphones of this machine. Names are filled in only when `names` is set, because asking for them costs
/// time that a dictation does not have to spend.
pub(crate) fn scan(names: bool) -> Result<Vec<Microphone>, MicError> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok());
    let devices = host.input_devices().map_err(crate::cpal_backend::error)?;
    Ok(devices
        .filter_map(|device| {
            let id = device.id().ok()?;
            let name = match names {
                true => device.description().ok()?.name().to_owned(),
                false => String::new(),
            };
            Some(Microphone {
                transport: transport(&device, id.id()),
                is_default: default.as_ref() == Some(&id),
                id: id.to_string(),
                name,
            })
        })
        .collect())
}

#[cfg(target_os = "macos")]
fn transport(_device: &cpal::Device, uid: &str) -> Transport {
    use crate::coreaudio;
    let transport = coreaudio::transport(uid);
    let own = transport == Transport::BuiltIn && coreaudio::is_own_microphone(uid);
    under_lid(transport, own, own.then(coreaudio::lid_closed).flatten())
}

/// What the lid makes of a microphone. Only the Mac's own one is cut off by it, not one in the headphone socket.
/// No answer about the lid means it is open.
#[cfg(any(target_os = "macos", test))]
fn under_lid(transport: Transport, own: bool, closed: Option<bool>) -> Transport {
    if transport == Transport::BuiltIn && own && closed == Some(true) {
        Transport::LidClosed
    } else {
        transport
    }
}

/// Windows says it in the description.
#[cfg(not(target_os = "macos"))]
fn transport(device: &cpal::Device, _uid: &str) -> Transport {
    use cpal::InterfaceType as Kind;
    match device.description().map(|d| d.interface_type()) {
        Ok(Kind::BuiltIn) => Transport::BuiltIn,
        Ok(Kind::Bluetooth) => Transport::Bluetooth,
        Ok(Kind::Usb) => Transport::Usb,
        Ok(Kind::Virtual) => Transport::Virtual,
        Ok(Kind::Aggregate) => Transport::Aggregate,
        _ => Transport::Other,
    }
}

/// The list for the app's menu. Opens nothing.
pub fn microphones() -> Result<Vec<Microphone>, MicError> {
    scan(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mic(id: &str, transport: Transport, is_default: bool) -> Microphone {
        Microphone {
            id: id.into(),
            name: format!("{id}'s name"),
            transport,
            is_default,
        }
    }

    fn picked(present: &[Microphone], choice: &MicChoice) -> Option<String> {
        pick(present, choice).map(|m| m.id.clone())
    }

    fn auto(present: &[Microphone]) -> Option<String> {
        picked(present, &MicChoice::Auto)
    }

    use Transport::{Bluetooth, BuiltIn, LidClosed, Phone, Usb, Virtual};

    /// The Mac's own microphone as [`scan`] would list it with the lid as given.
    fn own(closed: Option<bool>, is_default: bool) -> Microphone {
        mic("built", under_lid(BuiltIn, true, closed), is_default)
    }

    const SHUT: Option<bool> = Some(true);

    #[test]
    fn with_the_lid_shut_another_microphone_is_taken() {
        // A Bluetooth headset as the system's default: it, not the closed one that an open lid would give.
        let present = [own(SHUT, false), mic("far", Bluetooth, true)];
        assert_eq!(auto(&present).as_deref(), Some("far"));
        // The closed one as the default.
        let present = [own(SHUT, true), mic("usb", Usb, false)];
        assert_eq!(auto(&present).as_deref(), Some("usb"));
        let present = [own(SHUT, true), mic("far", Bluetooth, false)];
        assert_eq!(auto(&present).as_deref(), Some("far"));
        // No default, and a program that acts as a microphone listed first.
        let present = [
            own(SHUT, false),
            mic("loop", Virtual, false),
            mic("usb", Usb, false),
        ];
        assert_eq!(auto(&present).as_deref(), Some("usb"));
        let present = [own(SHUT, false), mic("far", Bluetooth, false)];
        assert_eq!(auto(&present).as_deref(), Some("far"));
    }

    #[test]
    fn a_closed_microphone_chosen_by_name_counts_as_unplugged() {
        let present = [own(SHUT, false), mic("far", Bluetooth, true)];
        let chosen = MicChoice::Device("built".into());
        assert_eq!(picked(&present, &chosen).as_deref(), Some("far"));
    }

    #[test]
    fn the_closed_one_is_taken_only_when_there_is_nothing_else() {
        assert_eq!(auto(&[own(SHUT, true)]).as_deref(), Some("built"));
        assert_eq!(auto(&[own(SHUT, false)]).as_deref(), Some("built"));
        let chosen = MicChoice::Device("built".into());
        assert_eq!(
            picked(&[own(SHUT, true)], &chosen).as_deref(),
            Some("built")
        );
    }

    #[test]
    fn an_open_lid_and_no_answer_leave_it_as_it_was() {
        for closed in [Some(false), None] {
            let present = [own(closed, false), mic("far", Bluetooth, true)];
            assert_eq!(auto(&present).as_deref(), Some("built"), "{closed:?}");
            let present = [own(closed, true), mic("usb", Usb, false)];
            assert_eq!(auto(&present).as_deref(), Some("built"), "{closed:?}");
        }
    }

    #[test]
    fn the_lid_cuts_off_only_the_macs_own_microphone() {
        assert_eq!(under_lid(BuiltIn, true, SHUT), LidClosed);
        // One in the headphone socket is built in and still hears.
        assert_eq!(under_lid(BuiltIn, false, SHUT), BuiltIn);
        assert_eq!(under_lid(Usb, false, SHUT), Usb);
        assert_eq!(LidClosed.label(), "built-in, lid closed");
    }

    #[test]
    fn auto_is_the_default_unless_it_is_a_headset_or_a_phone() {
        let present = [mic("built", BuiltIn, false), mic("usb", Usb, true)];
        assert_eq!(auto(&present).as_deref(), Some("usb"));
        for avoided in [Bluetooth, Phone] {
            let present = [mic("built", BuiltIn, false), mic("far", avoided, true)];
            assert_eq!(auto(&present).as_deref(), Some("built"), "{avoided:?}");
        }
        // A Mac without a built-in microphone keeps what the system says.
        let present = [mic("usb", Usb, false), mic("far", Bluetooth, true)];
        assert_eq!(auto(&present).as_deref(), Some("far"));
    }

    #[test]
    fn without_a_default_something_sensible_is_taken() {
        let present = [mic("bt", Bluetooth, false), mic("usb", Usb, false)];
        assert_eq!(auto(&present).as_deref(), Some("usb"));
        let present = [mic("usb", Usb, false), mic("built", BuiltIn, false)];
        assert_eq!(auto(&present).as_deref(), Some("built"));
        assert_eq!(auto(&[mic("bt", Bluetooth, false)]).as_deref(), Some("bt"));
        assert_eq!(auto(&[]), None);
    }

    #[test]
    fn the_users_choice_wins_and_a_missing_one_falls_back() {
        let present = [mic("built", BuiltIn, true), mic("far", Bluetooth, false)];
        let choose = |id: &str| picked(&present, &MicChoice::Device(id.into()));
        assert_eq!(choose("far").as_deref(), Some("far"));
        assert_eq!(choose("gone").as_deref(), Some("built"));
    }

    #[test]
    fn names_and_ids_are_not_printed() {
        let shown = format!("{:?}", mic("zyzzyva", Usb, true));
        assert!(!shown.contains("zyzzyva"), "{shown}");
    }
}
