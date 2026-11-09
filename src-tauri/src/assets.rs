//! Image files on disk, named by the hash of their PNG contents.

use base64::Engine;
use image::{ImageFormat, ImageReader};
use std::io::Cursor;
use std::path::{Path, PathBuf};

const THUMBNAIL_SIZE: u32 = 360;

pub struct StoredImage {
    pub hash: String,
    pub width: u32,
    pub height: u32,
    pub byte_size: i64,
}

fn image_path(dir: &Path, hash: &str) -> PathBuf {
    dir.join(format!("{hash}.png"))
}

fn thumbnail_path(dir: &Path, hash: &str) -> PathBuf {
    dir.join(format!("{hash}.thumb.png"))
}

/// Hashes come from the UI, so anything but a BLAKE3 hex digest is refused
/// before it can become part of a file path.
fn is_valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

/// Normalizes any supported image to PNG and stores it with a thumbnail.
pub fn store(dir: &Path, bytes: &[u8]) -> Result<StoredImage, String> {
    let decoded = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let mut png = Vec::new();
    decoded
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    let hash = blake3::hash(&png).to_hex().to_string();
    let path = image_path(dir, &hash);
    if !path.exists() {
        std::fs::write(&path, &png).map_err(|e| e.to_string())?;
        decoded
            .thumbnail(THUMBNAIL_SIZE, THUMBNAIL_SIZE)
            .save_with_format(thumbnail_path(dir, &hash), ImageFormat::Png)
            .map_err(|e| e.to_string())?;
    }
    Ok(StoredImage {
        hash,
        width: decoded.width(),
        height: decoded.height(),
        byte_size: png.len() as i64,
    })
}

pub fn read_image(dir: &Path, hash: &str) -> Result<Vec<u8>, String> {
    if !is_valid_hash(hash) {
        return Err("invalid image reference".into());
    }
    std::fs::read(image_path(dir, hash)).map_err(|e| e.to_string())
}

pub fn thumbnail_data_url(dir: &Path, hash: &str) -> Result<String, String> {
    if !is_valid_hash(hash) {
        return Err("invalid image reference".into());
    }
    let bytes = std::fs::read(thumbnail_path(dir, hash)).map_err(|e| e.to_string())?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:image/png;base64,{encoded}"))
}

pub fn remove(dir: &Path, hashes: &[String]) {
    for hash in hashes.iter().filter(|hash| is_valid_hash(hash)) {
        let _ = std::fs::remove_file(image_path(dir, hash));
        let _ = std::fs::remove_file(thumbnail_path(dir, hash));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, RgbaImage};

    fn encoded(format: ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::ImageRgba8(RgbaImage::new(800, 400))
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    #[test]
    fn same_picture_in_png_or_tiff_gets_one_hash() {
        let dir = tempfile::tempdir().unwrap();
        let png = store(dir.path(), &encoded(ImageFormat::Png)).unwrap();
        let tiff = store(dir.path(), &encoded(ImageFormat::Tiff)).unwrap();
        assert_eq!(png.hash, tiff.hash);
        assert_eq!((png.width, png.height), (800, 400));
    }

    #[test]
    fn thumbnail_is_available_then_removed() {
        let dir = tempfile::tempdir().unwrap();
        let stored = store(dir.path(), &encoded(ImageFormat::Png)).unwrap();
        assert!(thumbnail_data_url(dir.path(), &stored.hash)
            .unwrap()
            .starts_with("data:image/png;base64,"));
        remove(dir.path(), std::slice::from_ref(&stored.hash));
        assert!(read_image(dir.path(), &stored.hash).is_err());
    }

    #[test]
    fn path_traversal_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_image(dir.path(), "../../etc/passwd").is_err());
        assert!(thumbnail_data_url(dir.path(), "../secret").is_err());
    }

    #[test]
    fn garbage_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        assert!(store(dir.path(), b"not an image").is_err());
    }
}
