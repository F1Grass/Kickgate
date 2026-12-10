//! Back / forward between pages (the arrows at the top), like a browser.

use super::*;

#[derive(Default)]
pub(super) struct Nav {
    /// pages visited: the page and, for a playlist, which one
    stack: Vec<(Page, String)>,
    pos: usize,
    /// set while going back or forward, so that move is not noted as a new visit
    moving: bool,
}

impl App {
    /// Notes the page that is shown now (called after every page change).
    pub(super) fn note_page(&mut self) {
        if self.nav.moving {
            return;
        }
        let here = (self.ui.get_page(), if self.ui.get_page() == Page::Playlist { self.open_playlist.clone() } else { String::new() });
        if self.nav.stack.get(self.nav.pos) == Some(&here) {
            return;
        }
        if !self.nav.stack.is_empty() {
            self.nav.stack.truncate(self.nav.pos + 1);
        }
        self.nav.stack.push(here);
        // only the last 50 pages are kept
        if self.nav.stack.len() > 50 {
            self.nav.stack.remove(0);
        }
        self.nav.pos = self.nav.stack.len() - 1;
        self.refresh_nav();
    }

    pub(super) fn nav_step(&mut self, back: bool) {
        let to = if back { self.nav.pos.checked_sub(1) } else { Some(self.nav.pos + 1).filter(|p| *p < self.nav.stack.len()) };
        let Some(to) = to else { return };
        self.nav.pos = to;
        let (page, id) = self.nav.stack[to].clone();
        self.nav.moving = true;
        match page {
            Page::Playlist => self.open_playlist(id),
            // search results are still there
            Page::Search => self.ui.set_page(Page::Search),
            p => self.go(p),
        }
        self.nav.moving = false;
        self.refresh_nav();
    }

    fn refresh_nav(&mut self) {
        self.ui.set_can_back(self.nav.pos > 0);
        self.ui.set_can_forward(self.nav.pos + 1 < self.nav.stack.len());
    }
}
