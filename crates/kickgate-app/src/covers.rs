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
    /// the main colour of each cover (for "Light tint from the cover")
    colors: HashMap<String, (u8, u8, u8)>,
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

    /// The cover's main colour, once it is downloaded.
    pub fn color(&self, url: &str) -> Option<(u8, u8, u8)> {
        self.colors.get(url).copied()
    }

    pub fn insert(&mut self, url: &str, size: u32, pixels: SharedPixelBuffer<Rgba8Pixel>) {
        if self.colors.len() > MAX_KEPT {
            self.colors.clear();
        }
        self.colors.entry(url.to_string()).or_insert_with(|| main_color(&pixels));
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

/// A cover's main colour: the average of its more colourful pixels (grey and
/// near-black pixels say little about how a cover "feels").
pub fn main_color(px: &SharedPixelBuffer<Rgba8Pixel>) -> (u8, u8, u8) {
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    let (mut ar, mut ag, mut ab) = (0u64, 0u64, 0u64);
    let all = px.as_slice();
    for p in all.iter().step_by(3) {
        let (pr, pg, pb) = (p.r as i32, p.g as i32, p.b as i32);
        ar += pr as u64;
        ag += pg as u64;
        ab += pb as u64;
        let sat = pr.max(pg).max(pb) - pr.min(pg).min(pb);
        if sat > 40 && pr.max(pg).max(pb) > 50 {
            r += pr as u64;
            g += pg as u64;
            b += pb as u64;
            n += 1;
        }
    }
    let total = (all.len() as u64).div_ceil(3).max(1);
    if n * 20 < total {
        // a grey or black-and-white cover: use its plain average
        return ((ar / total) as u8, (ag / total) as u8, (ab / total) as u8);
    }
    ((r / n) as u8, (g / n) as u8, (b / n) as u8)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_red_cover_is_red() {
        let mut px = SharedPixelBuffer::<Rgba8Pixel>::new(4, 4);
        for p in px.make_mut_slice() {
            *p = Rgba8Pixel { r: 200, g: 30, b: 40, a: 255 };
        }
        assert_eq!(main_color(&px), (200, 30, 40));
    }
}
