use std::fs::OpenOptions;
use std::io::Write;
use std::sync::mpsc::Sender;

use block2::RcBlock;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSDictionary, NSError};
use objc2_web_kit::WKWebView;
use serde_json::{Value, json};

pub(super) fn capture(view: &WKWebView, path: &str, tx: Sender<Value>) {
    let path = path.to_owned();
    let completion = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        // non-null callback arguments stay alive for the duration of the call
        let result = if let Some(error) = unsafe { error.as_ref() } {
            Err(error.localizedDescription().to_string())
        } else if let Some(image) = unsafe { image.as_ref() } {
            encode_png(image)
        } else {
            Err("WebKit returned no snapshot".into())
        };
        let path = path.clone();
        let sender = tx.clone();
        if let Err(error) = std::thread::Builder::new().spawn(move || {
            let _ = sender.send(match result.and_then(|png| save_png(&png, &path)) {
                Ok(()) => json!({"ok": true, "path": path}),
                Err(error) => json!({"error": error}),
            });
        }) {
            let _ = tx.send(json!({"error": error.to_string()}));
        }
    });

    // the completion block is copied by WebKit and called on the main thread
    unsafe { view.takeSnapshotWithConfiguration_completionHandler(None, &completion) };
}

fn encode_png(image: &NSImage) -> Result<Vec<u8>, String> {
    let tiff = image
        .TIFFRepresentation()
        .ok_or("could not get snapshot image data")?;
    let bitmap =
        NSBitmapImageRep::imageRepWithData(&tiff).ok_or("could not decode snapshot image data")?;
    // the empty dictionary contains no values with incompatible types
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .ok_or("could not encode snapshot as PNG")?;

    Ok(png.to_vec())
}

fn save_png(bytes: &[u8], path: &str) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    // [create_new] atomically rejects existing files and symlinks at the destination
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| format!("could not create {path:?}: {error}"))?;
    file.write_all(bytes)
        .map_err(|error| format!("could not write {path:?}: {error}"))
}
