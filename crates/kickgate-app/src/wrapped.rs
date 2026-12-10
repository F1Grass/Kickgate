//! "Wrapped any time": draws a picture (1080 x 1920, the size of a phone story)
//! with your listening summary, ready to share. Everything is drawn here in
//! Rust from the numbers on the Stats page; nothing is uploaded anywhere.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{imageops, Rgba, RgbaImage};

const FONT: &[u8] = include_bytes!("../ui/fonts/SourceSerif4-Bold.ttf");
pub const W: u32 = 1080;
pub const H: u32 = 1920;

const BG: [u8; 3] = [0, 0, 0];
const ACCENT: [u8; 3] = [0x34, 0xc2, 0xa5];
const TEXT: [u8; 3] = [255, 255, 255];
const TEXT2: [u8; 3] = [0xa6, 0xa6, 0xa6];
const TEXT3: [u8; 3] = [0x6b, 0x6b, 0x6b];

/// One line of a top list.
pub struct Row {
    pub title: String,
    pub sub: String,
    /// the cover, already downloaded (square), if there is one
    pub cover: Option<image::DynamicImage>,
}

pub struct Summary {
    /// "Last 4 weeks", "All time", ...
    pub period: String,
    pub minutes: u32,
    pub songs: u32,
    pub artists: u32,
    pub streak: u32,
    pub top_songs: Vec<Row>,
    pub top_artists: Vec<String>,
}

fn blend(img: &mut RgbaImage, x: i32, y: i32, c: [u8; 3], a: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || a <= 0.0 {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    let a = a.min(1.0);
    for i in 0..3 {
        p[i] = (p[i] as f32 * (1.0 - a) + c[i] as f32 * a).round() as u8;
    }
}

/// Width of `text` at `px` pixels.
fn width(font: &FontRef, px: f32, text: &str) -> f32 {
    let f = font.as_scaled(PxScale::from(px));
    let mut w = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let id = f.glyph_id(ch);
        if let Some(p) = prev {
            w += f.kern(p, id);
        }
        w += f.h_advance(id);
        prev = Some(id);
    }
    w
}

/// Shortens `text` with "…" until it fits in `max` pixels.
fn fit(font: &FontRef, px: f32, text: &str, max: f32) -> String {
    if width(font, px, text) <= max {
        return text.to_string();
    }
    let mut s: Vec<char> = text.chars().collect();
    while !s.is_empty() {
        s.pop();
        let t: String = s.iter().collect::<String>().trim_end().to_string() + "…";
        if width(font, px, &t) <= max {
            return t;
        }
    }
    String::new()
}

/// Draws `text` with its baseline at `y`, starting at `x`. Returns where it ended.
fn text(img: &mut RgbaImage, font: &FontRef, px: f32, x: f32, y: f32, c: [u8; 3], s: &str) -> f32 {
    let scale = PxScale::from(px);
    let f = font.as_scaled(scale);
    let mut pen = x;
    let mut prev = None;
    for ch in s.chars() {
        let id = f.glyph_id(ch);
        if let Some(p) = prev {
            pen += f.kern(p, id);
        }
        let g = id.with_scale_and_position(scale, ab_glyph::point(pen, y));
        if let Some(o) = font.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, cov| blend(img, b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, c, cov));
        }
        pen += f.h_advance(id);
        prev = Some(id);
    }
    pen
}

fn rect(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, c: [u8; 3], a: f32) {
    for yy in y..y + h {
        for xx in x..x + w {
            blend(img, xx, yy, c, a);
        }
    }
}

/// 1 234 567 (thin spaces between thousands read well on a poster)
fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// Draws the whole picture.
pub fn render(s: &Summary) -> RgbaImage {
    let font = FontRef::try_from_slice(FONT).expect("bundled font");
    let mut img = RgbaImage::from_pixel(W, H, Rgba([BG[0], BG[1], BG[2], 255]));
    // a soft teal glow from the top-left corner
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            let d = ((x as f32 / W as f32).powi(2) + (y as f32 / (H as f32 * 0.55)).powi(2)).sqrt();
            let a = (1.0 - d).max(0.0).powf(2.2) * 0.45;
            blend(&mut img, x, y, ACCENT, a);
        }
    }
    let left = 90.0;
    let right = W as f32 - 90.0;
    text(&mut img, &font, 44.0, left, 150.0, TEXT, "Kickgate");
    let p = s.period.to_uppercase();
    let pw = width(&font, 30.0, &p);
    text(&mut img, &font, 30.0, right - pw, 150.0, TEXT2, &p);

    text(&mut img, &font, 92.0, left, 300.0, TEXT, "My music,");
    text(&mut img, &font, 92.0, left, 395.0, ACCENT, "wrapped.");

    // listening time
    let (big, unit) = if s.minutes >= 600 { (thousands((s.minutes as f32 / 60.0).round() as u32), "hours of music") } else { (thousands(s.minutes), "minutes of music") };
    let end = text(&mut img, &font, 170.0, left - 6.0, 600.0, TEXT, &big);
    text(&mut img, &font, 40.0, end + 24.0, 600.0, TEXT2, unit);

    // top songs
    let mut y = 710.0;
    text(&mut img, &font, 34.0, left, y, ACCENT, "TOP SONGS");
    y += 30.0;
    for (i, r) in s.top_songs.iter().take(5).enumerate() {
        let top = y as i32 + 10;
        text(&mut img, &font, 40.0, left, top as f32 + 70.0, TEXT3, &format!("{}", i + 1));
        let cx = left as i32 + 56;
        match &r.cover {
            Some(c) => {
                let c = c.resize_to_fill(96, 96, imageops::FilterType::Triangle).to_rgba8();
                imageops::overlay(&mut img, &c, cx as i64, top as i64);
            }
            None => rect(&mut img, cx, top, 96, 96, TEXT3, 0.5),
        }
        let tx = cx as f32 + 96.0 + 28.0;
        let title = fit(&font, 40.0, &r.title, right - tx);
        text(&mut img, &font, 40.0, tx, top as f32 + 44.0, TEXT, &title);
        let sub = fit(&font, 28.0, &r.sub, right - tx);
        text(&mut img, &font, 28.0, tx, top as f32 + 84.0, TEXT2, &sub);
        y += 112.0;
    }

    // top artists
    y += 50.0;
    text(&mut img, &font, 34.0, left, y, ACCENT, "TOP ARTISTS");
    y += 20.0;
    for (i, a) in s.top_artists.iter().take(5).enumerate() {
        y += 58.0;
        text(&mut img, &font, 40.0, left, y, TEXT3, &format!("{}", i + 1));
        let name = fit(&font, 46.0, a, right - left - 56.0);
        text(&mut img, &font, 46.0, left + 56.0, y, TEXT, &name);
    }

    // numbers along the bottom
    let stats = [(thousands(s.songs), "songs"), (thousands(s.artists), "artists"), (s.streak.to_string(), "day streak")];
    let col = (right - left) / 3.0;
    for (i, (n, l)) in stats.iter().enumerate() {
        let x = left + col * i as f32;
        text(&mut img, &font, 64.0, x, 1760.0, TEXT, n);
        text(&mut img, &font, 28.0, x, 1800.0, TEXT2, l);
    }
    rect(&mut img, left as i32, 1836, (right - left) as i32, 2, TEXT3, 0.6);
    text(&mut img, &font, 26.0, left, 1876.0, TEXT3, "Kickgate · open source Spotify client · github.com/F1Grass/Kickgate");
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_story_sized_picture() {
        let s = Summary {
            period: "Last 4 weeks".into(),
            minutes: 4321,
            songs: 312,
            artists: 97,
            streak: 12,
            top_songs: vec![Row { title: "A very long song title that will not fit on one line at all".into(), sub: "Someone".into(), cover: None }],
            top_artists: vec!["Static Orchard".into()],
        };
        let img = render(&s);
        assert_eq!((img.width(), img.height()), (W, H));
        // something was drawn in the title area
        assert!((240..300).any(|y| (90..600).any(|x| img.get_pixel(x, y)[0] > 200)));
    }

    #[test]
    fn groups_thousands() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(1234), "1 234");
        assert_eq!(thousands(1234567), "1 234 567");
    }
}
