//! A buffer's shared storage, written straight from the CPU. While a recorded or running
//! command buffer still uses the storage, a write swaps in a spare brought up to date, so what
//! was recorded reads the old bytes and what is recorded next reads the new: a small ring per
//! written buffer, as deep as the frames in flight.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[cfg(debug_assertions)]
use objc2_metal::MTLResource;
use parking_lot::Mutex;

use super::Shared;
use super::resource::BufferRaw;

/// Spares a written buffer keeps: one per frame the GPU may still be reading.
const SPARES: usize = 2;
pub(super) const SPARE_IDLE_COOLDOWN: Duration = Duration::from_secs(2);
/// Written ranges remembered, to bring a spare up to date by copying only what it misses.
const LOG: usize = 8;

/// Swaps made in the process. A pass that sees it change rebinds its buffers' current storage.
pub(super) static SWAPS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub(crate) struct Store {
    slots: Mutex<Slots>,
    /// The GPU writes this buffer (a copy into it, a writable storage binding, a staged queue
    /// write), so its storage is never swapped: a copy of the rest would miss what is in flight.
    pinned: AtomicBool,
    /// Every storage's size, which never changes.
    size: u64,
}

#[derive(Debug)]
struct Slots {
    current: Arc<BufferRaw>,
    /// Writes made so far, which numbers them.
    writes: u64,
    /// The latest writes' numbers and ranges.
    log: VecDeque<(u64, Range<u64>)>,
    /// Earlier storage, and how many writes it holds.
    spares: VecDeque<(Arc<BufferRaw>, u64)>,
    // Some while this store is registered for spare trimming.
    last_swap: Option<Instant>,
    swaps: u64,
    /// Bytes swaps copied forward, for tests.
    #[cfg(test)]
    copied: u64,
}

/// Whether anything besides the store holds `raw`: a command buffer's keep list, recorded or
/// running, holds what it uses until it completes.
fn idle(raw: &Arc<BufferRaw>) -> bool {
    Arc::strong_count(raw) == 1
}

impl Slots {
    fn write(&mut self, offset: u64, data: &[u8]) {
        self.current.write(offset, data);
        self.writes += 1;
        self.log.push_back((self.writes, offset..offset + data.len() as u64));
        if self.log.len() > LOG {
            self.log.pop_front();
        }
    }

    /// The span written since a storage holding `held` writes: everything if the log has lost
    /// some of them.
    fn missed(&self, held: u64) -> Range<u64> {
        if self.log.front().is_none_or(|(at, _)| *at > held + 1) && held < self.writes {
            return 0..self.current.size;
        }
        self.log.iter().filter(|(at, _)| *at > held).fold(0..0, |hull, (_, r)| {
            if hull.is_empty() { r.clone() } else { hull.start.min(r.start)..hull.end.max(r.end) }
        })
    }
}

impl Store {
    pub(super) fn new(raw: BufferRaw) -> Self {
        let size = raw.size;
        let slots = Slots {
            current: Arc::new(raw),
            writes: 0,
            log: VecDeque::new(),
            spares: VecDeque::new(),
            last_swap: None,
            swaps: 0,
            #[cfg(test)]
            copied: 0,
        };
        Store { slots: Mutex::new(slots), pinned: AtomicBool::new(false), size }
    }

    /// The storage commands recorded now read and write.
    pub(super) fn current(&self) -> Arc<BufferRaw> {
        self.slots.lock().current.clone()
    }

    /// Every storage's size in bytes.
    pub(super) fn size(&self) -> u64 {
        self.size
    }

    /// Notes that the GPU writes this buffer, which pins its storage.
    pub(super) fn gpu_write(&self) -> Arc<BufferRaw> {
        self.pinned.store(true, Ordering::Relaxed);
        self.current()
    }

    pub(super) fn pinned(&self) -> bool {
        self.pinned.load(Ordering::Relaxed)
    }

    /// Writes `data` at `offset` now if no recorded or running command uses the storage, which
    /// is then exactly as if the write came ahead of every command recorded or submitted later.
    /// Never runs callbacks: the writer may hold a lock one takes.
    pub(super) fn write_idle(&self, shared: &Shared, offset: u64, data: &[u8]) -> bool {
        for retired in [false, true] {
            // Buffers that completed since the last submit still hold their keep lists.
            if retired {
                shared.reap();
            }
            let mut slots = self.slots.lock();
            if idle(&slots.current) {
                slots.write(offset, data);
                return true;
            }
        }
        false
    }

    /// Writes `data` at `offset` for the commands recorded from now on; those recorded before
    /// keep reading the old bytes. False if the buffer is pinned, or if `may_swap`, asked under
    /// the store's lock, says the old storage must take the write too, so it must be staged.
    pub(super) fn write_ahead(
        self: &Arc<Self>,
        shared: &Shared,
        offset: u64,
        data: &[u8],
        may_swap: impl FnOnce() -> bool,
    ) -> bool {
        assert!(
            offset.checked_add(data.len() as u64).is_some_and(|end| end <= self.size),
            "a write past the end of a buffer"
        );
        if self.pinned() {
            return false;
        }
        if self.write_idle(shared, offset, data) {
            return true;
        }
        let mut slots = self.slots.lock();
        if !may_swap() {
            return false;
        }
        let size = self.size;
        let (next, held) = match slots.spares.iter().position(|(raw, _)| idle(raw)) {
            Some(i) => slots.spares.remove(i).expect("a spare"),
            None => {
                let fresh = BufferRaw::new(shared, size, None);
                #[cfg(debug_assertions)]
                if let Some(label) = slots.current.raw.label() {
                    fresh.raw.setLabel(Some(&label));
                }
                (Arc::new(fresh), u64::MAX)
            }
        };
        let missed = if held == u64::MAX { 0..size } else { slots.missed(held) };
        let end = offset + data.len() as u64; // in bounds, checked on entry
        // Only what the write leaves: a write over everything it missed copies nothing.
        let (before, after) = (missed.start..missed.end.min(offset), missed.start.max(end)..missed.end);
        #[cfg(test)]
        {
            slots.copied += before.end.saturating_sub(before.start) + after.end.saturating_sub(after.start);
        }
        next.copy_from(&slots.current, before);
        next.copy_from(&slots.current, after);
        let held = slots.writes;
        let old = std::mem::replace(&mut slots.current, next);
        slots.spares.push_back((old, held));
        if slots.spares.len() > SPARES {
            slots.spares.pop_front();
        }
        let register = slots.last_swap.replace(elaris_ui_core::time::now()).is_none();
        slots.write(offset, data);
        slots.swaps += 1;
        drop(slots);
        SWAPS.fetch_add(1, Ordering::Relaxed);
        if register {
            shared.register_spare_store(self);
        }
        true
    }

    /// Retains spares that GPU work still owns, even after the cooldown.
    fn trim_idle_spares(&self, now: Instant, force_idle: bool) -> bool {
        let mut slots = self.slots.lock();
        if force_idle || slots.last_swap.is_some_and(|last| now.saturating_duration_since(last) >= SPARE_IDLE_COOLDOWN)
        {
            slots.spares.retain(|(buffer, _)| !idle(buffer));
        }
        let keep_registered = !slots.spares.is_empty();
        if !keep_registered {
            slots.last_swap = None;
        }
        keep_registered
    }

    /// Spares held and swaps made, for tests.
    #[cfg(test)]
    pub(super) fn swaps(&self) -> (usize, u64) {
        let slots = self.slots.lock();
        (slots.spares.len(), slots.swaps)
    }

    /// Bytes swaps copied forward, for tests.
    #[cfg(test)]
    pub(super) fn copied(&self) -> u64 {
        self.slots.lock().copied
    }
}

impl Shared {
    fn register_spare_store(&self, store: &Arc<Store>) {
        let mut stores = self.spare_stores.lock();
        stores.push(Arc::downgrade(store));
        self.has_spares.store(true, Ordering::Release);
    }

    pub(super) fn trim_spares(&self, force_idle: bool) {
        if self.has_spares.load(Ordering::Acquire) {
            self.trim_spares_at(elaris_ui_core::time::now(), force_idle);
        }
    }

    pub(super) fn trim_spares_at(&self, now: Instant, force_idle: bool) {
        let mut stores = {
            let mut registry = self.spare_stores.lock();
            std::mem::take(&mut *registry)
        };
        // Never hold the registry lock while taking a store's lock.
        stores.retain(|weak| weak.upgrade().is_some_and(|store| store.trim_idle_spares(now, force_idle)));
        let mut registry = self.spare_stores.lock();
        registry.extend(stores);
        self.has_spares.store(!registry.is_empty(), Ordering::Release);
    }
}
