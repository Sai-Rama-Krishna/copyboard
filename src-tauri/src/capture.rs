//! Watches the pasteboard and turns new content into stored records.

use crate::db::{Kind, NewClip};
use crate::{assets, mac, now_ms, AppState};
use objc2::rc::autoreleasepool;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const POLL_INTERVAL: Duration = Duration::from_millis(400);
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 25 * 1024 * 1024;

pub fn start(app: AppHandle, state: Arc<AppState>) {
    std::thread::spawn(move || {
        // Whatever was copied before launch is not captured.
        let mut last = mac::change_count();
        loop {
            std::thread::sleep(POLL_INTERVAL);
            autoreleasepool(|_| {
                let current = mac::change_count();
                if current == last {
                    return;
                }
                last = current;
                match capture_once(&state) {
                    Ok(true) => {
                        let _ = app.emit("history-changed", ());
                    }
                    Ok(false) => {}
                    Err(error) => eprintln!("capture failed: {error}"),
                }
            });
        }
    });
}

fn capture_once(state: &AppState) -> Result<bool, String> {
    if state.paused.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let frontmost = mac::frontmost().info;
    if let Some(app) = &frontmost {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        if db.is_excluded(&app.bundle_id).map_err(|e| e.to_string())? {
            return Ok(false);
        }
    }
    let Some(content) = mac::read() else {
        return Ok(false);
    };
    let Some((kind, mut clip)) = prepare(content, state)? else {
        return Ok(false);
    };
    if let Some(app) = frontmost {
        clip.source_app_bundle = Some(app.bundle_id);
        clip.source_app_name = Some(app.name);
    }
    let mut db = state.db.lock().map_err(|e| e.to_string())?;
    db.insert_or_bump(kind, &clip, now_ms())
        .map_err(|e| e.to_string())?;
    let orphans = db.prune(state.max_items()).map_err(|e| e.to_string())?;
    drop(db);
    assets::remove(&state.assets_dir, &orphans);
    Ok(true)
}

fn prepare(content: mac::Content, state: &AppState) -> Result<Option<(Kind, NewClip)>, String> {
    Ok(match content {
        mac::Content::Text(text) => {
            if text.len() > MAX_TEXT_BYTES {
                return Ok(None);
            }
            let kind = classify(&text);
            let clip = NewClip {
                content_hash: content_hash(kind, text.as_bytes()),
                text: Some(text),
                ..Default::default()
            };
            Some((kind, clip))
        }
        mac::Content::Files(files) => {
            let joined = files.join("\n");
            let clip = NewClip {
                content_hash: content_hash(Kind::Files, joined.as_bytes()),
                files: Some(files),
                ..Default::default()
            };
            Some((Kind::Files, clip))
        }
        mac::Content::Image(bytes) => {
            if bytes.len() > MAX_IMAGE_BYTES {
                return Ok(None);
            }
            let stored = assets::store(&state.assets_dir, &bytes)?;
            let clip = NewClip {
                content_hash: content_hash(Kind::Image, stored.hash.as_bytes()),
                asset_hash: Some(stored.hash),
                width: Some(stored.width),
                height: Some(stored.height),
                byte_size: Some(stored.byte_size),
                ..Default::default()
            };
            Some((Kind::Image, clip))
        }
    })
}

fn content_hash(kind: Kind, bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(format!("{kind:?}\0").as_bytes());
    hasher.update(bytes);
    hasher.finalize().to_hex().to_string()
}

fn classify(text: &str) -> Kind {
    let trimmed = text.trim();
    let is_url = !trimmed.chars().any(char::is_whitespace)
        && ["http://", "https://", "ftp://"]
            .iter()
            .any(|scheme| trimmed.len() > scheme.len() && trimmed.starts_with(scheme));
    if is_url {
        Kind::Url
    } else {
        Kind::Text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_single_urls_only() {
        assert_eq!(classify("https://example.com/a?b=1"), Kind::Url);
        assert_eq!(classify("  http://example.com\n"), Kind::Url);
        assert_eq!(classify("see https://example.com now"), Kind::Text);
        assert_eq!(classify("https://"), Kind::Text);
        assert_eq!(classify("example.com"), Kind::Text);
    }

    #[test]
    fn hash_is_stable_and_separates_kinds() {
        assert_eq!(
            content_hash(Kind::Text, b"same"),
            content_hash(Kind::Text, b"same")
        );
        assert_ne!(
            content_hash(Kind::Text, b"same"),
            content_hash(Kind::Url, b"same")
        );
    }
}
