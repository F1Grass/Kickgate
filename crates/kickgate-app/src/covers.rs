//! Album covers: downloaded once, kept in memory, never saved to disk.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Size kept for list rows and tiles (they are drawn at 32-48 px, this leaves
/// room for screen scaling). A 320 px cover takes 400 KB in memory, this one 25 KB.
pub const SMALL: u32 = 80;
/// Size kept for the big cover of the song that plays (side panel).
pub const BIG: u32 = 320;
/// Most covers kept in memory (the oldest are dropped first).
const MAX_KEPT: usize = 600;

#[derive(Default)]
pub struct Covers {
    images: HashMap<String, Image>,
    order: Vec<String>,
    asked: HashSet<String>,
    missing: Vec<(String, u32)>,
}

fn key(url: &str, size: u32) -> String {
    format!("{size}|{url}")
}

impl Covers {
    /// The cover if it is here already. If not, it is noted for [`Covers::take_missing`].
    pub fn get(&mut self, url: &str) -> Option<Image> {
        self.get_sized(url, SMALL)
    }

    /// The small cover if it is here, without asking for it.
    pub fn peek(&self, url: &str) -> Option<Image> {
        self.images.get(&key(url, SMALL)).cloned()
    }

    /// The big version (only for the song that plays). Shows the small one meanwhile.
    pub fn get_big(&mut self, url: &str) -> Option<Image> {
        self.get_sized(url, BIG).or_else(|| self.images.get(&key(url, SMALL)).cloned())
    }

    fn get_sized(&mut self, url: &str, size: u32) -> Option<Image> {
        let k = key(url, size);
        if let Some(img) = self.images.get(&k) {
            return Some(img.clone());
        }
        if self.asked.insert(k) {
            self.missing.push((url.to_string(), size));
        }
        None
    }

    pub fn take_missing(&mut self) -> Vec<(String, u32)> {
        std::mem::take(&mut self.missing)
    }

    pub fn insert(&mut self, url: &str, size: u32, pixels: SharedPixelBuffer<Rgba8Pixel>) {
        let k = key(url, size);
        if self.order.len() >= MAX_KEPT {
            let old = self.order.remove(0);
            self.images.remove(&old);
            self.asked.remove(&old);
        }
        self.images.insert(k.clone(), Image::from_rgba8(pixels));
        self.order.push(k);
    }

    /// A download failed: allow asking again later.
    pub fn failed(&mut self, url: &str, size: u32) {
        self.asked.remove(&key(url, size));
    }
}

/// Downloads and decodes one cover (runs in the background).
pub async fn download(client: Arc<reqwest::Client>, url: String, side: u32) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let bytes = client.get(&url).send().await.map_err(|e| e.to_string())?.bytes().await.map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
        let img = if img.width() > side || img.height() > side { img.resize(side, side, image::imageops::FilterType::Triangle) } else { img };
        let rgba = img.to_rgba8();
        Ok(SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
    })
    .await
    .map_err(|e| e.to_string())?
}
