//! Album covers: downloaded once, kept in memory, never saved to disk.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Covers are drawn at most this big (the side panel); bigger ones are shrunk.
const MAX_SIDE: u32 = 320;
/// Most covers kept in memory (the oldest are dropped first).
const MAX_KEPT: usize = 1500;

#[derive(Default)]
pub struct Covers {
    images: HashMap<String, Image>,
    order: Vec<String>,
    asked: HashSet<String>,
    missing: Vec<String>,
}

impl Covers {
    /// The cover if it is here already. If not, it is noted for [`Covers::take_missing`].
    pub fn get(&mut self, url: &str) -> Option<Image> {
        if let Some(img) = self.images.get(url) {
            return Some(img.clone());
        }
        if self.asked.insert(url.to_string()) {
            self.missing.push(url.to_string());
        }
        None
    }

    pub fn take_missing(&mut self) -> Vec<String> {
        std::mem::take(&mut self.missing)
    }

    pub fn insert(&mut self, url: String, pixels: SharedPixelBuffer<Rgba8Pixel>) {
        if self.order.len() >= MAX_KEPT {
            let old = self.order.remove(0);
            self.images.remove(&old);
            self.asked.remove(&old);
        }
        self.images.insert(url.clone(), Image::from_rgba8(pixels));
        self.order.push(url);
    }

    /// A download failed: allow asking again later.
    pub fn failed(&mut self, url: &str) {
        self.asked.remove(url);
    }
}

/// Downloads and decodes one cover (runs in the background).
pub async fn download(client: Arc<reqwest::Client>, url: String) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let bytes = client.get(&url).send().await.map_err(|e| e.to_string())?.bytes().await.map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
        let img = if img.width() > MAX_SIDE || img.height() > MAX_SIDE { img.thumbnail(MAX_SIDE, MAX_SIDE) } else { img };
        let rgba = img.to_rgba8();
        Ok(SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
    })
    .await
    .map_err(|e| e.to_string())?
}
