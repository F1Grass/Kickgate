//! Album covers: downloaded once, kept in memory, never saved to disk.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Size kept for list rows and tiles (they are drawn at 32-48 px, this leaves
/// room for screen scaling up to 200%). A 640 px cover takes 1.6 MB in memory, this one 36 KB.
pub const SMALL: u32 = 96;
/// Size kept for tiles drawn at 120-180 px (Made for you, playlists found by search).
pub const MEDIUM: u32 = 240;
/// Size kept for the big cover of the song that plays (side panel, full screen).
/// Only the newest few are kept: one is 1.6 MB in memory.
pub const BIG: u32 = 640;
const BIG_KEPT: usize = 2;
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

    /// The tile version (Made for you, playlists). Shows the small one meanwhile.
    pub fn get_medium(&mut self, url: &str) -> Option<Image> {
        self.get_sized(url, MEDIUM).or_else(|| self.images.get(&key(url, SMALL)).cloned())
    }

    /// The big version (only for the song that plays). Shows a smaller one meanwhile.
    pub fn get_big(&mut self, url: &str) -> Option<Image> {
        self.get_sized(url, BIG)
            .or_else(|| self.images.get(&key(url, MEDIUM)).cloned())
            .or_else(|| self.images.get(&key(url, SMALL)).cloned())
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

    #[cfg(test)]
    fn peek_sized(&self, url: &str, size: u32) -> bool {
        self.images.contains_key(&key(url, size))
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
        if size == BIG {
            // keep only the newest big covers
            let bigs: Vec<String> = self.order.iter().filter(|o| o.starts_with(&format!("{BIG}|"))).cloned().collect();
            for old in bigs.iter().take(bigs.len().saturating_sub(BIG_KEPT - 1)) {
                self.order.retain(|o| o != old);
                self.images.remove(old);
                self.asked.remove(old);
            }
        }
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

/// Spotify's album covers come in 64, 300 and 640 px under the same name with a
/// different prefix: the big cover asks for the 640 px one. Other pictures stay as they are.
pub fn source_for(url: &str, size: u32) -> String {
    if size == BIG {
        url.replacen("ab67616d00001e02", "ab67616d0000b273", 1)
    } else {
        url.to_string()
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
    fn big_covers_use_the_640_px_picture() {
        let u = "https://i.scdn.co/image/ab67616d00001e02abc";
        assert_eq!(source_for(u, BIG), "https://i.scdn.co/image/ab67616d0000b273abc");
        assert_eq!(source_for(u, SMALL), u);
    }

    #[test]
    fn only_two_big_covers_are_kept() {
        let mut c = Covers::default();
        for i in 0..4 {
            c.insert(&format!("u{i}"), BIG, SharedPixelBuffer::new(1, 1));
        }
        assert_eq!(c.images.len(), 2);
        assert!(c.peek_sized("u3", BIG) && c.peek_sized("u2", BIG));
    }

    #[test]
    fn a_red_cover_is_red() {
        let mut px = SharedPixelBuffer::<Rgba8Pixel>::new(4, 4);
        for p in px.make_mut_slice() {
            *p = Rgba8Pixel { r: 200, g: 30, b: 40, a: 255 };
        }
        assert_eq!(main_color(&px), (200, 30, 40));
    }
}
