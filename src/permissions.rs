//! Autorisations macOS : accessibilité (clavier global + collage).

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

/// Vrai si l'app a l'autorisation d'accessibilité. Avec `prompt`, macOS
/// affiche sa boîte de dialogue « Vokal souhaite contrôler cet ordinateur ».
pub fn accessibility_granted(prompt: bool) -> bool {
    unsafe {
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::from(prompt))]);
        AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef())
    }
}

/// Ouvre Réglages Système › Confidentialité › Accessibilité.
pub fn open_accessibility_settings() {
    open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
}

/// Ouvre Réglages Système › Confidentialité › Micro.
pub fn open_microphone_settings() {
    open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone");
}

fn open_url(url: &str) {
    let _ = std::process::Command::new("open").arg(url).spawn();
}

/// État de l'autorisation micro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Microphone {
    NotDetermined,
    Denied,
    Authorized,
}

pub fn microphone_status() -> Microphone {
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        return Microphone::Authorized;
    };
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => Microphone::Authorized,
        AVAuthorizationStatus::NotDetermined => Microphone::NotDetermined,
        _ => Microphone::Denied,
    }
}

/// Affiche la demande d'accès au micro de macOS si elle n'a jamais été faite.
pub fn request_microphone() {
    use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
    if microphone_status() != Microphone::NotDetermined {
        return;
    }
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        return;
    };
    let handler = block2::RcBlock::new(|granted: objc2::runtime::Bool| {
        tracing::info!("Accès au micro : {}", granted.as_bool());
    });
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &handler) };
}
