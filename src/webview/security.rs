//! Site permissions, failed page loads, stored site data and signature checks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, GetNonDefaultPermissionSettingsCompletedHandler,
    NavigationCompletedEventHandler, PermissionRequestedEventHandler,
    SetPermissionStateCompletedHandler,
};
use windows::Win32::Security::Cryptography::{
    BCryptCreateHash, BCryptDestroyHash, BCryptDestroyKey, BCryptFinishHash, BCryptGenRandom, BCryptHash,
    BCryptHashData, BCryptVerifySignature, CryptDecodeObjectEx, BCRYPT_HASH_HANDLE,
    CryptImportPublicKeyInfoEx2, BCRYPT_KEY_HANDLE, BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO,
    BCRYPT_SHA1_ALG_HANDLE, BCRYPT_SHA256_ALGORITHM, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, CERT_PUBLIC_KEY_INFO,
    CRYPT_IMPORT_PUBLIC_KEY_FLAGS, X509_ASN_ENCODING, X509_PUBLIC_KEY_INFO,
};
use windows_core::{Interface, BOOL, HSTRING};
use wry::{WebView, WebViewExtWindows};

use super::windows::read_text;
use super::{ChildWebView, PageEvent};
use crate::guard::Guard;
use crate::passwords::origin_of;
use crate::types::SitePermission;

/// The engine's permissions and the names used in settings and storage.
const KINDS: [(COREWEBVIEW2_PERMISSION_KIND, &str); 10] = [
    (COREWEBVIEW2_PERMISSION_KIND_CAMERA, "camera"),
    (COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, "microphone"),
    (COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, "location"),
    (COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, "notifications"),
    (COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, "clipboard"),
    (COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS, "sensors"),
    (COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS, "downloads"),
    (COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE, "files"),
    (COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS, "fonts"),
    (COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES, "midi"),
];

type Pending = (ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral);

thread_local! {
    /// Requests waiting for the user, by number.
    static ASKED: RefCell<(u64, HashMap<u64, Pending>)> = RefCell::default();
}

pub fn is_for_calls(kind: &str) -> bool {
    matches!(kind, "microphone" | "camera")
}

fn state_of(allowed: bool) -> COREWEBVIEW2_PERMISSION_STATE {
    if allowed {
        COREWEBVIEW2_PERMISSION_STATE_ALLOW
    } else {
        COREWEBVIEW2_PERMISSION_STATE_DENY
    }
}

/// Answer permission requests from the user's rules, or pass them on to be asked.
pub(super) fn attach_permissions(
    webview: &WebView,
    guard: Guard,
    private: bool,
    report: Rc<dyn Fn(PageEvent)>,
) {
    let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        unsafe {
            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
            args.PermissionKind(&mut kind)?;
            // Music and video sites queue one track after another.
            if kind == COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY {
                return args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
            }
            // The browser keeps the answers; the engine must ask every time.
            if let Ok(args3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                let _ = args3.SetSavesInProfile(false);
            }
            let known = KINDS.iter().find(|(k, _)| *k == kind).map(|(_, name)| *name);
            let origin = origin_of(&read_text(|p| args.Uri(p)));
            let (Some(kind), Some(origin)) = (known, origin) else {
                return args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
            };
            if let Some(allowed) = guard.permission(&origin, kind, private) {
                if allowed && is_for_calls(kind) {
                    report(PageEvent::InCall);
                }
                return args.SetState(state_of(allowed));
            }
            let pending = (args.clone(), args.GetDeferral()?);
            let id = ASKED.with_borrow_mut(|(last, list)| {
                *last += 1;
                list.insert(*last, pending);
                *last
            });
            report(PageEvent::PermissionAsked {
                id,
                origin,
                kind: kind.to_string(),
            });
        }
        Ok(())
    }));
    let mut token = 0;
    let _ = unsafe { webview.webview().add_PermissionRequested(&handler, &mut token) };
}

pub fn answer_permission(id: u64, allowed: bool) {
    let pending = ASKED.with_borrow_mut(|(_, list)| list.remove(&id));
    if let Some((args, deferral)) = pending {
        unsafe {
            let _ = args.SetState(state_of(allowed));
            let _ = deferral.Complete();
        }
    }
}

/// Report when the main page is there, or could not be reached.
pub(super) fn attach_completion(webview: &WebView, report: Rc<dyn Fn(PageEvent)>) {
    let handler = NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
        let (Some(sender), Some(args)) = (sender, args) else {
            return Ok(());
        };
        let mut ok = BOOL::default();
        let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
        unsafe {
            args.IsSuccess(&mut ok)?;
            args.WebErrorStatus(&mut status)?;
            let stopped = status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
            let url = read_text(|p| sender.Source(p));
            // A site that answers with an error page did load.
            let mut code = 0;
            if let Ok(args) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                let _ = args.HttpStatusCode(&mut code);
            }
            let answered = ok.as_bool() || code != 0;
            report(if answered || stopped {
                PageEvent::LoadFinished(url)
            } else {
                let has_bad_certificate = matches!(
                    status,
                    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
                        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
                        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
                        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID
                );
                PageEvent::LoadFailed { url, has_bad_certificate }
            });
        }
        Ok(())
    }));
    let mut token = 0;
    let _ = unsafe { webview.webview().add_NavigationCompleted(&handler, &mut token) };
}

impl ChildWebView {
    /// Hand over the answers that versions before 0.5 left in the engine, and clear
    /// them there so that the browser's own list is the only one.
    pub fn take_engine_permissions(&self, done: impl FnOnce(Vec<SitePermission>) + 'static) {
        let Ok(profile) = self
            .profile()
            .and_then(|p| p.cast::<ICoreWebView2Profile4>())
        else {
            return;
        };
        let owner = profile.clone();
        let mut done = Some(done);
        let handler =
            GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |_, list| {
                let (Some(list), Some(done)) = (list, done.take()) else {
                    return Ok(());
                };
                let mut found = Vec::new();
                let mut count = 0;
                unsafe {
                    list.Count(&mut count)?;
                    for i in 0..count {
                        let setting = list.GetValueAtIndex(i)?;
                        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                        let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
                        setting.PermissionKind(&mut kind)?;
                        setting.PermissionState(&mut state)?;
                        let site = read_text(|p| setting.PermissionOrigin(p));
                        let known = KINDS.iter().find(|(k, _)| *k == kind);
                        let (Some((_, name)), Some(origin)) = (known, origin_of(&site)) else {
                            continue;
                        };
                        found.push(SitePermission {
                            origin,
                            kind: name.to_string(),
                            allowed: state == COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                        });
                        let _ = owner.SetPermissionState(
                            kind,
                            &HSTRING::from(site),
                            COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
                            &SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(()))),
                        );
                    }
                }
                done(found);
                Ok(())
            }));
        let _ = unsafe { profile.GetNonDefaultPermissionSettings(&handler) };
    }

    /// Delete everything one site has stored.
    pub fn clear_site_data(&self, origin: &str, done: impl FnOnce(bool) + 'static) {
        let params = serde_json::json!({ "origin": origin, "storageTypes": "all" }).to_string();
        let mut done = Some(done);
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, _| {
                if let Some(done) = done.take() {
                    done(result.is_ok());
                }
                Ok(())
            }));
        let _ = unsafe {
            self.inner.webview().CallDevToolsProtocolMethod(
                &HSTRING::from("Storage.clearDataForOrigin"),
                &HSTRING::from(params),
                &handler,
            )
        };
    }
}

/// 32 characters that nobody can guess.
pub fn random_token() -> String {
    let mut bytes = [0; 16];
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert!(status.is_ok(), "Windows has no random numbers");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A number below `limit`, each as likely as the next.
pub fn random_below(limit: usize) -> usize {
    let limit = u64::try_from(limit).unwrap_or(u64::MAX).max(1);
    // What is left over at the top would favor the small numbers.
    let fair = u64::MAX - u64::MAX % limit;
    loop {
        let mut bytes = [0; 8];
        let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        assert!(status.is_ok(), "Windows has no random numbers");
        let number = u64::from_ne_bytes(bytes);
        if number < fair {
            return (number % limit) as usize;
        }
    }
}

/// Only to ask a service for leaked passwords that sorts them this way.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut hash = [0; 20];
    let _ = unsafe { BCryptHash(BCRYPT_SHA1_ALG_HANDLE, None, data, &mut hash) };
    hash
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    let _ = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    hash
}

/// The SHA-256 of a file of any size, a piece at a time.
pub fn sha256_of_file(path: &std::path::Path) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    struct Hash(BCRYPT_HASH_HANDLE);
    impl Drop for Hash {
        fn drop(&mut self) {
            let _ = unsafe { BCryptDestroyHash(self.0) };
        }
    }
    let mut file = std::fs::File::open(path)?;
    let mut hash = Hash(BCRYPT_HASH_HANDLE::default());
    unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash.0, None, None, 0) }.ok()?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            read => unsafe { BCryptHashData(hash.0, &buffer[..read], 0) }.ok()?,
        }
    }
    let mut out = [0; 32];
    unsafe { BCryptFinishHash(hash.0, &mut out, 0) }.ok()?;
    Ok(out)
}

/// Check an RSA signature (PKCS #1 v1.5) over a SHA-256 hash. `key` is DER encoded.
pub fn verify_rsa(key: &[u8], hash: &[u8; 32], signature: &[u8]) -> bool {
    unsafe {
        let mut size = 0;
        let decode = |out: Option<*mut core::ffi::c_void>, size: &mut u32| {
            CryptDecodeObjectEx(X509_ASN_ENCODING, X509_PUBLIC_KEY_INFO, key, 0, None, out, size)
        };
        if decode(None, &mut size).is_err() {
            return false;
        }
        // The structure points into the same buffer, which must be aligned for it.
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        if decode(Some(buffer.as_mut_ptr().cast()), &mut size).is_err() {
            return false;
        }
        let mut handle = BCRYPT_KEY_HANDLE::default();
        let imported = CryptImportPublicKeyInfoEx2(
            X509_ASN_ENCODING,
            buffer.as_ptr().cast::<CERT_PUBLIC_KEY_INFO>(),
            CRYPT_IMPORT_PUBLIC_KEY_FLAGS(0),
            None,
            &mut handle,
        );
        if imported.is_err() {
            return false;
        }
        let padding = BCRYPT_PKCS1_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
        };
        let status = BCryptVerifySignature(
            handle,
            Some((&raw const padding).cast()),
            hash,
            signature,
            BCRYPT_PAD_PKCS1,
        );
        let _ = BCryptDestroyKey(handle);
        status.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_refuses_bad_signatures() {
        assert_eq!(sha256(b"abc")[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert!(random_token().len() == 32 && random_token() != random_token());
        assert!(!verify_rsa(b"no key", &sha256(b"abc"), b"no signature"));
    }
}
