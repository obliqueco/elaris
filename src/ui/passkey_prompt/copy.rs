// SPDX-License-Identifier: GPL-3.0-only

//! What each passkey step says. Titles name the site; details say what the user can do.

use elaris::engine_api::{ChoiceKind, PasskeyMessage, PhoneState, PinReason};

pub(super) const CANCEL: &str = "Cancel";
pub(super) const OK: &str = "OK";
pub(super) const CONTINUE: &str = "Continue";

/// The sheet names the site above its title, so titles need not.
pub(super) fn action_title(creates_passkey: bool) -> &'static str {
    if creates_passkey {
        "Create a passkey"
    } else {
        "Sign in with a passkey"
    }
}

pub(super) fn succeeded_title(creates_passkey: bool) -> &'static str {
    if creates_passkey {
        "Passkey created"
    } else {
        "Signed in"
    }
}

pub(super) const NO_PASSKEY_TITLE: &str = "No passkey for this site";

pub(super) fn no_passkey_detail() -> &'static str {
    if cfg!(target_os = "macos") {
        "Passkeys from other browsers and from iCloud Keychain are not available in Elaris. Sign in another way, then create a passkey here."
    } else {
        "Passkeys from other browsers are not available in Elaris. Sign in another way, then create a passkey here."
    }
}

pub(super) fn choice_detail(kind: ChoiceKind) -> &'static str {
    match kind {
        ChoiceKind::PasskeysNotRead if cfg!(target_os = "macos") => {
            "Elaris could not read your passkeys from the keychain."
        }
        ChoiceKind::PasskeysNotRead => {
            "Elaris could not read your passkeys. The keyring that keeps them can be locked."
        }
        kind if kind.is_other_ways() => "Elaris could not confirm that it is you.",
        kind if kind.creates_passkey() => "Choose where to keep the passkey.",
        _ => "Choose a passkey to sign in with.",
    }
}

pub(super) fn security_key_detail(has_phone: bool) -> &'static str {
    if has_phone {
        "Scan this code with your phone's camera, or connect your security key and touch it."
    } else {
        "Connect your security key and touch it."
    }
}

/// What the user is told about the phone instead of its QR code, or nothing while it shows.
pub(super) fn phone_status(state: PhoneState) -> Option<&'static str> {
    match state {
        PhoneState::ShowsQrCode => None,
        PhoneState::BluetoothIsOff => Some("Turn on Bluetooth on this computer to use your phone."),
        PhoneState::BluetoothIsNotAllowed => {
            Some("Allow Elaris to use Bluetooth in this computer's settings to use your phone.")
        }
        PhoneState::NoBluetooth => {
            Some("This computer has no Bluetooth, so it cannot use your phone.")
        }
        PhoneState::Connecting => Some("Connecting to your phone…"),
        PhoneState::WaitingForUser => Some("Continue on your phone."),
    }
}

pub(super) struct PinCopy {
    pub(super) title: &'static str,
    pub(super) detail: String,
    pub(super) field: &'static str,
    pub(super) field_again: &'static str,
    pub(super) retry: Option<&'static str>,
}

pub(super) fn pin(reason: PinReason, site: &str, shortest: usize) -> PinCopy {
    let (title, detail, field) = match reason {
        PinReason::SecurityKeyRequired | PinReason::SecurityKeyWrong => (
            "Enter the PIN of your security key",
            format!("Your security key needs its PIN for {site}."),
            "PIN of the security key",
        ),
        PinReason::NewBrowserPin => (
            "Choose a PIN for your passkeys",
            format!(
                "Elaris asks for this PIN each time you use a passkey that it keeps. Use at least {shortest} characters. If you forget the PIN, those passkeys are lost."
            ),
            "New PIN for your passkeys",
        ),
        PinReason::BrowserPinRequired | PinReason::BrowserPinWrong => (
            "Enter the PIN of your passkeys",
            format!("Elaris needs the PIN of your passkeys for {site}."),
            "PIN of your passkeys",
        ),
    };
    let retry = reason.is_retry().then_some(match reason {
        PinReason::BrowserPinWrong => {
            "That PIN was not correct. Try again. If you forgot the PIN, remove your passkeys in Settings to choose a new one."
        }
        _ => "That PIN was not correct. Try again.",
    });
    PinCopy {
        title,
        detail,
        field,
        field_again: "PIN again",
        retry,
    }
}

/// The title and detail of a message; both may name the site.
pub(super) fn message(message: PasskeyMessage, site: &str) -> (String, Option<String>) {
    use PasskeyMessage::*;
    let no_passkey = "Sign in another way, or use the device that has your passkey for this site.";
    let has_passkey = format!("It has a passkey for your account on {site}, so it needs no other.");
    match message {
        SecurityKeyHasNoPasskey => (
            format!("No passkey for {site} on this security key"),
            Some("Sign in another way, or use the security key that has your passkey for this site.".to_owned()),
        ),
        SecurityKeyAlreadyHasPasskey => (
            "This security key already has your passkey".to_owned(),
            Some(has_passkey),
        ),
        SecurityKeyPinBlocked => (
            "This security key takes no more PINs".to_owned(),
            Some("Remove the key and connect it again to try once more. After too many wrong PINs, a key must be reset before it works again.".to_owned()),
        ),
        SecurityKeyNotSupported => (format!("This security key cannot do what {site} asks for"), None),
        PhoneHasNoPasskey => (
            format!("No passkey for {site} on this phone"),
            Some(no_passkey.to_owned()),
        ),
        PhoneAlreadyHasPasskey => (
            "This phone already has your passkey".to_owned(),
            Some(has_passkey),
        ),
        PhoneNotSupported => (format!("This phone cannot do what {site} asks for"), None),
    }
}
