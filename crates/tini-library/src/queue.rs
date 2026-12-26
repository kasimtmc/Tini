//! The play queue: track ids only, with shuffle, repeat and a plain-text saved form.

/// What happens when the queue reaches its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// An ordered list of track ids with a current position.
///
/// While shuffle is off, `original` mirrors `order`. While it is on, `original`
/// keeps the unshuffled order so turning shuffle off can restore it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Queue {
    order: Vec<i64>,
    current: Option<usize>,
    shuffle: bool,
    repeat: Repeat,
    original: Vec<i64>,
    seed: u64,
}

/// Small deterministic LCG (Knuth MMIX constants); no `rand` dependency.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn shuffled(mut rest: Vec<i64>, seed: u64) -> Vec<i64> {
    let mut rng = Lcg(seed);
    for i in (1..rest.len()).rev() {
        let j = (rng.next() % (i as u64 + 1)) as usize;
        rest.swap(i, j);
    }
    rest
}

impl Queue {
    pub fn new() -> Queue {
        Queue::default()
    }

    /// Replaces the whole queue. A `start` outside the list leaves nothing current.
    /// If shuffle is on, the new order is shuffled with the last seed, `start` first.
    pub fn replace(&mut self, ids: Vec<i64>, start: usize) {
        self.current = (start < ids.len()).then_some(start);
        self.original = ids.clone();
        self.order = ids;
        if self.shuffle {
            self.apply_shuffle(self.seed);
        }
    }

    /// Inserts after the current track (at the front when nothing is current).
    pub fn play_next(&mut self, ids: &[i64]) {
        let at = self.current.map_or(0, |c| c + 1);
        self.order.splice(at..at, ids.iter().copied());
        if self.shuffle {
            let at = self
                .current_id()
                .and_then(|id| self.original.iter().position(|&x| x == id))
                .map_or(self.original.len(), |p| p + 1);
            self.original.splice(at..at, ids.iter().copied());
        } else {
            self.sync_original();
        }
    }

    pub fn add(&mut self, ids: &[i64]) {
        self.order.extend_from_slice(ids);
        if self.shuffle {
            self.original.extend_from_slice(ids);
        } else {
            self.sync_original();
        }
    }

    /// Moves one item; `current` keeps pointing at the same track. Out of range is ignored.
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.order.len() || to >= self.order.len() {
            return;
        }
        let id = self.order.remove(from);
        self.order.insert(to, id);
        if let Some(c) = self.current {
            self.current = Some(if c == from {
                to
            } else if from < c && to >= c {
                c - 1
            } else if from > c && to <= c {
                c + 1
            } else {
                c
            });
        }
        self.sync_original();
    }

    /// Removing the current track makes the next one current (or none at the end).
    pub fn remove(&mut self, index: usize) {
        if index >= self.order.len() {
            return;
        }
        let id = self.order.remove(index);
        if self.shuffle {
            if let Some(p) = self.original.iter().position(|&x| x == id) {
                self.original.remove(p);
            }
        } else {
            self.sync_original();
        }
        if let Some(c) = self.current {
            if index < c {
                self.current = Some(c - 1);
            } else if index == c && c >= self.order.len() {
                self.current = None;
            }
        }
    }

    pub fn items(&self) -> &[i64] {
        &self.order
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn current_id(&self) -> Option<i64> {
        self.current.and_then(|c| self.order.get(c).copied())
    }

    /// Next track. `Repeat::One` returns the same one; `Repeat::All` wraps; at the
    /// end with `Repeat::Off` it returns None and leaves `current` where it was.
    pub fn advance(&mut self) -> Option<i64> {
        let c = self.current?;
        if self.repeat == Repeat::One {
            return self.current_id();
        }
        if c + 1 < self.order.len() {
            self.current = Some(c + 1);
        } else if self.repeat == Repeat::All {
            self.current = Some(0);
        } else {
            return None;
        }
        self.current_id()
    }

    /// Previous track. At the start it wraps with `Repeat::All`, else stays put.
    pub fn back(&mut self) -> Option<i64> {
        let c = self.current?;
        if c > 0 {
            self.current = Some(c - 1);
        } else if self.repeat == Repeat::All {
            self.current = Some(self.order.len() - 1);
        }
        self.current_id()
    }

    pub fn jump(&mut self, index: usize) -> Option<i64> {
        if index >= self.order.len() {
            return None;
        }
        self.current = Some(index);
        self.current_id()
    }

    /// On: the current track goes first and the rest are shuffled with `seed`.
    /// Off: the original order comes back with `current` on the same track.
    pub fn set_shuffle(&mut self, on: bool, seed: u64) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.seed = seed;
            self.original = self.order.clone();
            self.apply_shuffle(seed);
        } else {
            let id = self.current_id();
            self.order = std::mem::take(&mut self.original);
            self.current = id.and_then(|id| self.order.iter().position(|&x| x == id));
        }
    }

    pub fn set_repeat(&mut self, r: Repeat) {
        self.repeat = r;
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    /// Drops ids that no longer exist. If the current track is gone, the next
    /// surviving one becomes current.
    pub fn retain(&mut self, exists: impl Fn(i64) -> bool) {
        let before = self
            .current
            .map(|c| self.order[..c].iter().filter(|&&i| exists(i)).count());
        self.order.retain(|&i| exists(i));
        self.original.retain(|&i| exists(i));
        self.current = before.filter(|&c| c < self.order.len());
    }

    pub fn to_text(&self, position_ms: u64) -> String {
        let mut s = String::from("tini-queue 1\n");
        match self.current {
            Some(c) => s.push_str(&format!("current {c}\n")),
            None => s.push_str("current -\n"),
        }
        s.push_str(&format!("position {position_ms}\n"));
        s.push_str(&format!("shuffle {}\n", u8::from(self.shuffle)));
        let r = match self.repeat {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        };
        s.push_str(&format!("repeat {r}\n"));
        for id in &self.order {
            s.push_str(&format!("id {id}\n"));
        }
        if self.shuffle {
            for id in &self.original {
                s.push_str(&format!("orig {id}\n"));
            }
        }
        s
    }

    /// Parses the saved form. None for another header or a malformed known line.
    /// While shuffle is on, `orig` lines carry the unshuffled order; if they are
    /// missing or differ from the ids, the current order is taken as original.
    pub fn from_text(s: &str) -> Option<(Queue, u64)> {
        let mut lines = s.lines();
        if lines.next()?.trim() != "tini-queue 1" {
            return None;
        }
        let mut q = Queue::new();
        let mut current = None;
        let mut position = 0;
        let mut orig: Vec<i64> = Vec::new();
        for line in lines {
            let (key, val) = line.split_once(' ').unwrap_or((line, ""));
            let val = val.trim();
            match key {
                "current" => {
                    current = if val == "-" {
                        None
                    } else {
                        Some(val.parse::<usize>().ok()?)
                    }
                }
                "position" => position = val.parse().ok()?,
                "shuffle" => {
                    q.shuffle = match val {
                        "0" => false,
                        "1" => true,
                        _ => return None,
                    }
                }
                "repeat" => {
                    q.repeat = match val {
                        "off" => Repeat::Off,
                        "all" => Repeat::All,
                        "one" => Repeat::One,
                        _ => return None,
                    }
                }
                "id" => q.order.push(val.parse().ok()?),
                "orig" => orig.push(val.parse().ok()?),
                _ => {}
            }
        }
        q.current = current.filter(|&c| c < q.order.len());
        q.original = q.order.clone();
        if q.shuffle && !orig.is_empty() {
            let (mut a, mut b) = (orig.clone(), q.order.clone());
            a.sort_unstable();
            b.sort_unstable();
            if a == b {
                q.original = orig;
            }
        }
        Some((q, position))
    }

    fn sync_original(&mut self) {
        if !self.shuffle {
            self.original = self.order.clone();
        }
    }

    /// Shuffles `order` in place, keeping the current track first.
    fn apply_shuffle(&mut self, seed: u64) {
        let first = self.current.map(|c| self.order.remove(c));
        let mut order = shuffled(std::mem::take(&mut self.order), seed);
        if let Some(id) = first {
            order.insert(0, id);
            self.current = Some(0);
        }
        self.order = order;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(ids: &[i64], start: usize) -> Queue {
        let mut q = Queue::new();
        q.replace(ids.to_vec(), start);
        q
    }

    #[test]
    fn replace_starts_at_index() {
        let q = q(&[10, 20, 30], 1);
        assert_eq!(q.items(), &[10, 20, 30]);
        assert_eq!(q.current(), Some(1));
        assert_eq!(q.current_id(), Some(20));
        assert_eq!(Queue::new().current(), None);
    }

    #[test]
    fn shuffle_and_repeat_are_readable() {
        let mut q = q(&[1, 2, 3], 0);
        assert!(!q.shuffle());
        assert_eq!(q.repeat(), Repeat::Off);
        q.set_shuffle(true, 7);
        q.set_repeat(Repeat::One);
        assert!(q.shuffle());
        assert_eq!(q.repeat(), Repeat::One);
    }

    #[test]
    fn play_next_inserts_after_current() {
        let mut q = q(&[1, 2, 3], 1);
        q.play_next(&[8, 9]);
        assert_eq!(q.items(), &[1, 2, 8, 9, 3]);
        assert_eq!(q.current_id(), Some(2));
        q.add(&[7]);
        assert_eq!(q.items(), &[1, 2, 8, 9, 3, 7]);
    }

    #[test]
    fn move_keeps_current_track() {
        let mut q = q(&[1, 2, 3, 4], 1);
        q.move_item(3, 0);
        assert_eq!(q.items(), &[4, 1, 2, 3]);
        assert_eq!(q.current_id(), Some(2));
        q.move_item(2, 3);
        assert_eq!(q.items(), &[4, 1, 3, 2]);
        assert_eq!(q.current_id(), Some(2));
        q.move_item(9, 0);
        assert_eq!(q.items(), &[4, 1, 3, 2]);
    }

    #[test]
    fn remove_current_moves_to_next() {
        let mut q = q(&[1, 2, 3], 1);
        q.remove(1);
        assert_eq!(q.items(), &[1, 3]);
        assert_eq!(q.current_id(), Some(3));
        q.remove(1);
        assert_eq!(q.items(), &[1]);
        assert_eq!(q.current(), None);
        q.remove(5);
        assert_eq!(q.items(), &[1]);
    }

    #[test]
    fn repeat_all_wraps() {
        let mut q = q(&[1, 2], 0);
        assert_eq!(q.advance(), Some(2));
        assert_eq!(q.advance(), None);
        q.set_repeat(Repeat::All);
        assert_eq!(q.advance(), Some(1));
        assert_eq!(q.back(), Some(2));
        assert_eq!(q.jump(0), Some(1));
        assert_eq!(q.jump(5), None);
    }

    #[test]
    fn repeat_one_stays() {
        let mut q = q(&[1, 2], 0);
        q.set_repeat(Repeat::One);
        assert_eq!(q.advance(), Some(1));
        assert_eq!(q.current(), Some(0));
        assert_eq!(q.back(), Some(1));
    }

    #[test]
    fn shuffle_keeps_current_first_and_restores() {
        let ids: Vec<i64> = (1..=10).collect();
        let mut q = q(&ids, 4);
        q.set_shuffle(true, 42);
        assert_eq!(q.items()[0], 5);
        assert_eq!(q.current(), Some(0));
        let mut sorted = q.items().to_vec();
        sorted.sort();
        assert_eq!(sorted, ids);
        assert_ne!(q.items(), &ids[..]);
        q.add(&[11]);
        q.set_shuffle(false, 0);
        let mut want = ids.clone();
        want.push(11);
        assert_eq!(q.items(), &want[..]);
        assert_eq!(q.current(), Some(4));
        assert_eq!(q.current_id(), Some(5));
    }

    #[test]
    fn round_trips_through_text() {
        let mut a = q(&[5, 6, 7], 2);
        a.set_repeat(Repeat::All);
        let text = a.to_text(1234);
        assert!(text.starts_with("tini-queue 1\n"));
        let (b, pos) = Queue::from_text(&text).unwrap();
        assert_eq!(pos, 1234);
        assert_eq!(a, b);
        let (e, _) = Queue::from_text(&Queue::new().to_text(0)).unwrap();
        assert_eq!(e.current(), None);
        let (c, _) = Queue::from_text(&format!("{text}future thing\n")).unwrap();
        assert_eq!(c, a);
    }

    #[test]
    fn shuffled_queue_round_trips_and_unshuffles() {
        let ids: Vec<i64> = (1..=8).collect();
        let mut a = q(&ids, 3);
        a.set_shuffle(true, 7);
        let (mut b, _) = Queue::from_text(&a.to_text(0)).unwrap();
        assert_eq!(b.items(), a.items());
        assert_eq!(b.current(), a.current());
        b.set_shuffle(false, 0);
        assert_eq!(b.items(), &ids[..]);
        assert_eq!(b.current(), Some(3));
        assert!(!q(&ids, 0).to_text(0).contains("orig"));
    }

    #[test]
    fn from_text_rejects_other_header() {
        assert!(Queue::from_text("tini-queue 2\ncurrent -\n").is_none());
        assert!(Queue::from_text("").is_none());
        assert!(Queue::from_text("id 1\n").is_none());
    }

    #[test]
    fn queue_drops_missing_tracks_on_reload() {
        let mut q = q(&[1, 2, 3, 4], 2);
        q.retain(|id| id != 2);
        assert_eq!(q.items(), &[1, 3, 4]);
        assert_eq!(q.current_id(), Some(3));
        q.retain(|id| id != 3);
        assert_eq!(q.items(), &[1, 4]);
        assert_eq!(q.current_id(), Some(4));
    }
}
