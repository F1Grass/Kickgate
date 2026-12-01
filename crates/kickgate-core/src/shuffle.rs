//! True shuffle: every song exactly once, in a truly random order.
//!
//! Spotify's shuffle is famous for feeling "not random" (the same songs come up
//! again and again). Kickgate uses a plain Fisher–Yates shuffle, so every order
//! is equally likely and nothing repeats until every song has played. The only
//! extra rule: when it can, it avoids the same artist twice in a row, which is
//! what people notice most as "this isn't random".

/// Small, fast random number generator (xorshift64*). Not for passwords,
/// perfect for shuffling songs.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15 | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A random number in 0..n (n > 0), without the bias of a plain `%`.
    pub fn below(&mut self, n: usize) -> usize {
        let n = n as u64;
        let zone = u64::MAX - (u64::MAX % n);
        loop {
            let v = self.next_u64();
            if v < zone {
                return (v % n) as usize;
            }
        }
    }
}

/// One song to shuffle: its ID and main artist.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Item {
    pub id: String,
    #[serde(default)]
    pub artist: String,
}

/// Returns the song IDs in a new random order.
pub fn shuffle(items: &[Item], seed: u64) -> Vec<String> {
    let mut rng = Rng::new(seed);
    let mut v: Vec<&Item> = items.iter().collect();
    // Fisher–Yates
    for i in (1..v.len()).rev() {
        let j = rng.below(i + 1);
        v.swap(i, j);
    }
    // Same artist twice in a row: swap the second one with the next song by
    // someone else. Only moves songs a little, so the order stays random.
    for i in 1..v.len() {
        if v[i].artist.is_empty() || v[i].artist != v[i - 1].artist {
            continue;
        }
        if let Some(k) = (i + 1..v.len()).find(|&k| v[k].artist != v[i - 1].artist) {
            v.swap(i, k);
        }
    }
    v.into_iter().map(|i| i.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<Item> {
        (0..n)
            .map(|i| Item {
                id: format!("s{i}"),
                artist: format!("a{}", i % 5),
            })
            .collect()
    }

    #[test]
    fn every_song_exactly_once() {
        let list = items(50);
        let mut out = shuffle(&list, 42);
        assert_eq!(out.len(), 50);
        out.sort();
        out.dedup();
        assert_eq!(out.len(), 50);
    }

    #[test]
    fn different_seeds_give_different_orders() {
        let list = items(30);
        assert_ne!(shuffle(&list, 1), shuffle(&list, 2));
    }

    #[test]
    fn avoids_same_artist_back_to_back() {
        let list = items(40);
        let out = shuffle(&list, 7);
        let artist = |id: &String| list.iter().find(|i| &i.id == id).unwrap().artist.clone();
        for w in out.windows(2) {
            assert_ne!(artist(&w[0]), artist(&w[1]));
        }
    }

    #[test]
    fn fair_first_song() {
        // each of 4 songs should start the shuffle about 1/4 of the time
        let list = items(4);
        let mut counts = [0u32; 4];
        for seed in 0..4000u64 {
            let first = shuffle(&list, seed.wrapping_mul(0x1234_5678_9ABC)).remove(0);
            counts[first[1..].parse::<usize>().unwrap()] += 1;
        }
        for c in counts {
            assert!((800..1200).contains(&c), "{counts:?}");
        }
    }
}
