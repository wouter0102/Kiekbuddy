//! Photo viewer state machine: navigation within a context (album / month /
//! drive / search result), zoom, info panel, full screen and slideshow.
//!
//! The viewer is strictly read-only: there is no delete, move, rename or edit
//! event. Offline photos are shown from the cached preview when available.

use serde::{Deserialize, Serialize};

pub const MIN_ZOOM: f64 = 1.0;
pub const MAX_ZOOM: f64 = 4.0;
pub const ZOOM_STEPS: [f64; 4] = [1.5, 2.0, 3.0, 4.0];
/// Zoom level that means "fit to window".
pub const ZOOM_FIT: f64 = 1.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewerState {
    /// Ordered photo ids in the current browsing context.
    pub ids: Vec<i64>,
    /// Index into `ids`.
    pub index: usize,
    pub info_open: bool,
    pub slideshow: bool,
    pub fullscreen: bool,
    /// 1.0 = fit to window, up to 4.0.
    pub zoom: f64,
    /// Pan offset in screen pixels (only meaningful when zoomed).
    pub pan_x: f64,
    pub pan_y: f64,
    /// Timestamp (ms) of the last slideshow advance, set on the first tick.
    pub last_advance_ms: Option<u64>,
    pub slideshow_interval_ms: u64,
    pub slideshow_loop: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ViewerEvent {
    Next,
    Prev,
    /// Jump to a photo id within the current context (e.g. from the filmstrip).
    Open(i64),
    ToggleInfo,
    ToggleSlideshow {
        now_ms: u64,
    },
    ToggleFullscreen,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    PanBy {
        dx: f64,
        dy: f64,
    },
    /// Called periodically while the viewer is open (e.g. every 250 ms).
    Tick {
        now_ms: u64,
    },
    Exit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewerEffect {
    /// Load the cached preview (fast, also works when the drive is offline).
    LoadPreview(i64),
    /// Load the original file (for zoom / large screens); requires the drive.
    LoadOriginal(i64),
    /// Warm the cache for a neighbouring photo.
    Prefetch(i64),
    /// Playback state changed (pause/resume prefetch loops, etc.).
    SlideshowChanged(bool),
    Exit,
}

impl ViewerState {
    /// Open the viewer on `photo_id` within `ids`. Returns `None` if the id is not in the list.
    pub fn open(
        ids: &[i64],
        photo_id: i64,
        slideshow_interval_ms: u64,
        slideshow_loop: bool,
    ) -> Option<Self> {
        let index = ids.iter().position(|id| *id == photo_id)?;
        let mut v = ViewerState {
            ids: ids.to_vec(),
            index,
            info_open: false,
            slideshow: false,
            fullscreen: false,
            zoom: ZOOM_FIT,
            pan_x: 0.0,
            pan_y: 0.0,
            last_advance_ms: None,
            slideshow_interval_ms: slideshow_interval_ms.max(1000),
            slideshow_loop,
        };
        v.last_advance_ms = None;
        Some(v)
    }

    pub fn current(&self) -> Option<i64> {
        self.ids.get(self.index).copied()
    }

    pub fn count(&self) -> usize {
        self.ids.len()
    }

    /// 1-based position for "12 van 84".
    pub fn position(&self) -> usize {
        self.index + 1
    }

    pub fn is_zoomed(&self) -> bool {
        self.zoom > ZOOM_FIT + f64::EPSILON
    }

    fn load_effects(&self) -> Vec<ViewerEffect> {
        let mut fx = Vec::new();
        if let Some(cur) = self.current() {
            fx.push(ViewerEffect::LoadPreview(cur));
            if self.is_zoomed() {
                fx.push(ViewerEffect::LoadOriginal(cur));
            }
        }
        let n = self.ids.len();
        if self.index + 1 < n {
            fx.push(ViewerEffect::Prefetch(self.ids[self.index + 1]));
        }
        if self.index > 0 {
            fx.push(ViewerEffect::Prefetch(self.ids[self.index - 1]));
        }
        fx
    }

    fn go_to(&mut self, new_index: usize) -> Vec<ViewerEffect> {
        if new_index == self.index || new_index >= self.ids.len() {
            return vec![];
        }
        self.index = new_index;
        self.zoom = ZOOM_FIT;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.load_effects()
    }

    pub fn apply(&mut self, event: ViewerEvent) -> Vec<ViewerEffect> {
        use ViewerEvent::*;
        match event {
            Next => {
                if self.index + 1 < self.ids.len() {
                    self.go_to(self.index + 1)
                } else {
                    vec![]
                }
            }
            Prev => {
                if self.index > 0 {
                    self.go_to(self.index - 1)
                } else {
                    vec![]
                }
            }
            Open(id) => match self.ids.iter().position(|x| *x == id) {
                Some(i) => self.go_to(i),
                None => vec![],
            },
            ToggleInfo => {
                self.info_open = !self.info_open;
                vec![]
            }
            ToggleSlideshow { now_ms } => {
                self.slideshow = !self.slideshow;
                self.last_advance_ms = if self.slideshow { Some(now_ms) } else { None };
                if self.slideshow {
                    self.info_open = false;
                }
                vec![ViewerEffect::SlideshowChanged(self.slideshow)]
            }
            ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                vec![]
            }
            ZoomIn => {
                let next = ZOOM_STEPS
                    .iter()
                    .copied()
                    .find(|z| *z > self.zoom + 1e-9)
                    .unwrap_or(MAX_ZOOM);
                self.zoom = next.min(MAX_ZOOM);
                let mut fx = Vec::new();
                if let Some(cur) = self.current() {
                    fx.push(ViewerEffect::LoadOriginal(cur));
                }
                fx
            }
            ZoomOut => {
                let prev = ZOOM_STEPS
                    .iter()
                    .copied()
                    .rev()
                    .find(|z| *z < self.zoom - 1e-9)
                    .unwrap_or(ZOOM_FIT);
                self.zoom = prev.max(MIN_ZOOM);
                if !self.is_zoomed() {
                    self.pan_x = 0.0;
                    self.pan_y = 0.0;
                }
                vec![]
            }
            ZoomReset => {
                self.zoom = ZOOM_FIT;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
                vec![]
            }
            PanBy { dx, dy } => {
                if self.is_zoomed() {
                    self.pan_x += dx;
                    self.pan_y += dy;
                }
                vec![]
            }
            Tick { now_ms } => {
                if !self.slideshow {
                    return vec![];
                }
                let last = *self.last_advance_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(last) < self.slideshow_interval_ms {
                    return vec![];
                }
                self.last_advance_ms = Some(now_ms);
                if self.index + 1 < self.ids.len() {
                    self.go_to(self.index + 1)
                } else if self.slideshow_loop && !self.ids.is_empty() {
                    self.go_to(0)
                } else {
                    self.slideshow = false;
                    self.last_advance_ms = None;
                    vec![ViewerEffect::SlideshowChanged(false)]
                }
            }
            Exit => {
                vec![ViewerEffect::Exit]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> ViewerState {
        ViewerState::open(&[10, 20, 30], 20, 5000, true).unwrap()
    }

    #[test]
    fn opens_on_requested_photo_and_navigates_without_wrapping() {
        let mut v = opened();
        assert_eq!(v.current(), Some(20));
        assert_eq!(v.position(), 2);
        assert_eq!(v.count(), 3);
        let fx = v.apply(ViewerEvent::Next);
        assert_eq!(v.current(), Some(30));
        assert!(fx.contains(&ViewerEffect::LoadPreview(30)));
        assert!(fx.contains(&ViewerEffect::Prefetch(20)));
        // at the end: Next is a no-op and arrows would be disabled
        assert!(v.apply(ViewerEvent::Next).is_empty());
        assert_eq!(v.current(), Some(30));
        // Prev works, then jump by id
        v.apply(ViewerEvent::Prev);
        assert_eq!(v.current(), Some(20));
        v.apply(ViewerEvent::Open(10));
        assert_eq!(v.current(), Some(10));
        assert!(v.apply(ViewerEvent::Prev).is_empty());
        // opening an id not in context returns None
        assert!(ViewerState::open(&[10, 20], 99, 5000, true).is_none());
    }

    #[test]
    fn zoom_and_pan() {
        let mut v = opened();
        assert!(!v.is_zoomed());
        v.apply(ViewerEvent::PanBy { dx: 10.0, dy: 5.0 });
        assert_eq!((v.pan_x, v.pan_y), (0.0, 0.0), "no panning while fit");
        let fx = v.apply(ViewerEvent::ZoomIn);
        assert_eq!(v.zoom, 1.5);
        assert!(fx.contains(&ViewerEffect::LoadOriginal(20)));
        v.apply(ViewerEvent::PanBy { dx: 10.0, dy: 5.0 });
        assert_eq!((v.pan_x, v.pan_y), (10.0, 5.0));
        v.apply(ViewerEvent::ZoomIn);
        v.apply(ViewerEvent::ZoomIn);
        v.apply(ViewerEvent::ZoomIn);
        assert_eq!(v.zoom, 4.0);
        v.apply(ViewerEvent::ZoomIn);
        assert_eq!(v.zoom, 4.0);
        v.apply(ViewerEvent::ZoomOut);
        assert_eq!(v.zoom, 3.0);
        v.apply(ViewerEvent::ZoomReset);
        assert_eq!(v.zoom, 1.0);
        assert_eq!((v.pan_x, v.pan_y), (0.0, 0.0));
        // Navigating resets zoom.
        v.apply(ViewerEvent::ZoomIn);
        v.apply(ViewerEvent::Next);
        assert_eq!(v.zoom, 1.0);
    }

    #[test]
    fn info_and_fullscreen_toggle() {
        let mut v = opened();
        v.apply(ViewerEvent::ToggleInfo);
        assert!(v.info_open);
        v.apply(ViewerEvent::ToggleInfo);
        assert!(!v.info_open);
        v.apply(ViewerEvent::ToggleFullscreen);
        assert!(v.fullscreen);
    }

    #[test]
    fn slideshow_advances_and_loops() {
        let mut v = opened();
        v.apply(ViewerEvent::Open(10));
        let fx = v.apply(ViewerEvent::ToggleSlideshow { now_ms: 1000 });
        assert_eq!(fx, vec![ViewerEffect::SlideshowChanged(true)]);
        assert!(v.slideshow);
        // not yet due
        assert!(v.apply(ViewerEvent::Tick { now_ms: 4000 }).is_empty());
        assert_eq!(v.current(), Some(10));
        // due → next
        let fx = v.apply(ViewerEvent::Tick { now_ms: 6000 });
        assert_eq!(v.current(), Some(20));
        assert!(fx.contains(&ViewerEffect::LoadPreview(20)));
        v.apply(ViewerEvent::Tick { now_ms: 11000 });
        assert_eq!(v.current(), Some(30));
        // end → loop back to the first
        v.apply(ViewerEvent::Tick { now_ms: 16000 });
        assert_eq!(v.current(), Some(10));
        // toggling off stops ticks
        v.apply(ViewerEvent::ToggleSlideshow { now_ms: 17000 });
        assert!(!v.slideshow);
        assert!(v.apply(ViewerEvent::Tick { now_ms: 99000 }).is_empty());
        assert_eq!(v.current(), Some(10));
    }

    #[test]
    fn slideshow_without_loop_stops_at_end() {
        let mut v = ViewerState::open(&[1, 2], 2, 3000, false).unwrap();
        v.apply(ViewerEvent::ToggleSlideshow { now_ms: 0 });
        let fx = v.apply(ViewerEvent::Tick { now_ms: 3000 });
        assert_eq!(fx, vec![ViewerEffect::SlideshowChanged(false)]);
        assert!(!v.slideshow);
        assert_eq!(v.current(), Some(2));
    }

    #[test]
    fn exit_returns_effect() {
        let mut v = opened();
        assert_eq!(v.apply(ViewerEvent::Exit), vec![ViewerEffect::Exit]);
    }
}
