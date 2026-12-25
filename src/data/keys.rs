// SPDX-License-Identifier: GPL-3.0-only
//! The data key (DataKeyStore.kt, SealedFile.kt): a random AES-256 key kept in the keyring
//! (gnome-keyring, through the Secret Service), which encrypts the list of recordings and the
//! transcripts at rest (AES-256-GCM). It works without a PIN and is separate from the app lock.
//!
//! A new key is only made when the keyring answered and has none; when the keyring can't be
//! reached (or is locked), there is no key for now and nothing is overwritten.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use aes_gcm::aead::{Aead, KeyInit};
use rand::RngCore;

const MAGIC: &[u8] = b"RCSEAL1\n";

static KEY: Mutex<Option<[u8; 32]>> = Mutex::new(None);
/// One look-up (and at most one new key) at a time: the list and the transcripts load together.
static GETTING: Mutex<()> = Mutex::new(());

fn attrs() -> HashMap<&'static str, String> {
    HashMap::from([("application", crate::app_id().to_string()), ("kind", "data-key".to_string())])
}

/// Keyring calls give up after this: a keyring that never answers (or an unlock prompt nobody
/// sees) must not leave the app waiting for ever.
const KEYRING_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

enum Found {
    Key([u8; 32]),
    None,
    Error,
}

async fn fetch() -> Found {
    tokio::time::timeout(KEYRING_WAIT, fetch_now()).await.unwrap_or(Found::Error)
}

async fn fetch_now() -> Found {
    let Ok(kr) = oo7::Keyring::new().await else { return Found::Error };
    if kr.unlock().await.is_err() {
        return Found::Error;
    }
    let Ok(items) = kr.search_items(&attrs()).await else { return Found::Error };
    let Some(item) = items.first() else { return Found::None };
    match item.secret().await {
        Ok(s) => <[u8; 32]>::try_from(&s[..]).map(Found::Key).unwrap_or(Found::Error),
        Err(_) => Found::Error,
    }
}

async fn store(key: [u8; 32]) -> bool {
    tokio::time::timeout(KEYRING_WAIT, store_now(key)).await.unwrap_or(false)
}

async fn store_now(key: [u8; 32]) -> bool {
    let Ok(kr) = oo7::Keyring::new().await else { return false };
    kr.unlock().await.ok();
    kr.create_item("RecorderCtrl data key", &attrs(), key.to_vec(), true).await.is_ok()
}

/// The data key; with [create], one is made when the keyring has none. Call on a worker thread.
pub fn get(create: bool) -> Option<[u8; 32]> {
    if crate::hook!("RECORDERCTRL_NO_KEYRING").ok().is_some() {
        return None;
    }
    let _one_at_a_time = GETTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = *KEY.lock().unwrap() {
        return Some(k);
    }
    let found = crate::rt::block_on(fetch());
    let key = match found {
        Found::Key(k) => Some(k),
        Found::None if create => {
            let mut k = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut k);
            // Only used once it's safely in the keyring.
            if crate::rt::block_on(store(k)) && matches!(crate::rt::block_on(fetch()), Found::Key(x) if x == k) { Some(k) } else { None }
        }
        _ => None,
    };
    if let Some(k) = key {
        *KEY.lock().unwrap() = Some(k);
    }
    key
}

/// "Try again": asks the keyring again. The key that was found before stays when it doesn't answer.
pub fn again() {
    if crate::hook!("RECORDERCTRL_NO_KEYRING").ok().is_some() {
        return;
    }
    let _one_at_a_time = GETTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Found::Key(k) = crate::rt::block_on(fetch()) {
        *KEY.lock().unwrap() = Some(k);
    }
}

/// Whether something waits for the key (see [when_there]).
static WAITING: AtomicBool = AtomicBool::new(false);

/// Without a key, what is new was saved as an ordinary file: [seal] encrypts it once the keyring answers.
pub fn when_there(seal: fn()) {
    if WAITING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let mut wait = 5;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            if !WAITING.load(Ordering::SeqCst) {
                return;
            }
            if get(true).is_some() {
                break;
            }
            wait = (wait * 2).min(300);
        }
        // (Before: what is saved meanwhile may ask for it again.)
        if WAITING.swap(false, Ordering::SeqCst) {
            seal();
        }
    });
}

/// When the app closes: the last try, but it doesn't keep you waiting.
pub fn before_the_end(seal: fn()) {
    if !WAITING.swap(false, Ordering::SeqCst) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if get(true).is_some() {
            seal();
        }
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
}

#[cfg(test)]
pub fn set_for_test(k: [u8; 32]) {
    *KEY.lock().unwrap() = Some(k);
}

pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn seal(key: &[u8; 32], plain: &[u8]) -> Option<Vec<u8>> {
    let c = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let nonce = aes_gcm::Nonce::try_from(&iv[..]).ok()?;
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&iv);
    out.extend(c.encrypt(&nonce, plain).ok()?);
    // Checked before it's used: what's written must open again.
    if open(key, &out).as_deref() != Some(plain) {
        return None;
    }
    Some(out)
}

pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let body = sealed.strip_prefix(MAGIC)?;
    if body.len() < 28 {
        return None;
    }
    let c = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    let nonce = aes_gcm::Nonce::try_from(&body[..12]).ok()?;
    c.decrypt(&nonce, &body[12..]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open() {
        let k = [7u8; 32];
        let s = seal(&k, b"hello").unwrap();
        assert!(is_sealed(&s));
        assert_eq!(open(&k, &s).unwrap(), b"hello");
        assert!(open(&[8u8; 32], &s).is_none());
        let mut bad = s.clone();
        let n = bad.len() - 1;
        bad[n] ^= 1;
        assert!(open(&k, &bad).is_none());
        assert!(!is_sealed(b"[{\"id\":1}]"));
    }
}
