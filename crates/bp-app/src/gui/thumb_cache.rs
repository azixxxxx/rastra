//! Byte-budgeted LRU GPU texture slot allocator for Library thumbnails (`ADR-0009 §5`).
//!
//! Slot `1` is permanently reserved for the Studio hero canvas.
//! Slots `2..=128` (`127` slots max) form the LRU thumbnail pool governed by an explicit
//! GPU byte budget (`20 MiB` macOS / `16 MiB` Windows default, trimming to `4 MiB` when
//! Library is inactive or minimized), pinning currently visible cards and evicting
//! offscreen LRU slots before admitting new uploads.

use std::collections::{HashMap, HashSet};

use bp_ui::virtual_grid::AssetId;

/// Reserved presenter image slot for the Studio hero canvas (never allocated or evicted).
pub const HERO_IMAGE_SLOT: u32 = 1;
/// First slot owned by the Library thumbnail LRU pool.
pub const THUMB_SLOT_MIN: u32 = 2;
/// Last slot owned by the Library thumbnail LRU pool (`BP_UI_MAX_IMAGES = 128`).
pub const THUMB_SLOT_MAX: u32 = 128;
/// Default GPU byte budget for Library thumbnails on macOS / non-Windows (`20 MiB`).
#[allow(dead_code)]
pub const MACOS_GPU_THUMB_BUDGET_BYTES: u64 = 20 * 1024 * 1024;
/// Default GPU byte budget for Library thumbnails on Windows (`16 MiB`).
#[allow(dead_code)]
pub const WINDOWS_GPU_THUMB_BUDGET_BYTES: u64 = 16 * 1024 * 1024;
/// Trimmed GPU byte budget when leaving `GuiView::Library` or minimizing (`4 MiB`).
pub const INACTIVE_GPU_THUMB_BUDGET_BYTES: u64 = 4 * 1024 * 1024;
/// Platform-default GPU byte budget for Library thumbnails (`20 MiB` Mac, `16 MiB` Win).
#[cfg(target_os = "windows")]
pub const DEFAULT_GPU_THUMB_BUDGET_BYTES: u64 = WINDOWS_GPU_THUMB_BUDGET_BYTES;
/// Platform-default GPU byte budget for Library thumbnails (`20 MiB` Mac, `16 MiB` Win).
#[cfg(not(target_os = "windows"))]
pub const DEFAULT_GPU_THUMB_BUDGET_BYTES: u64 = MACOS_GPU_THUMB_BUDGET_BYTES;
/// Standard thumbnail decode dimensions (`640x360` RGBA8 = `921,600 B`).
pub const THUMB_DECODE_W: u32 = 640;
pub const THUMB_DECODE_H: u32 = 360;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbInsertReject {
    InvalidSize,
    ExceedsBudget,
    /// All resident entries are currently pinned visible and budget cannot admit another entry.
    BudgetPinned,
}

#[derive(Clone, Copy, Debug)]
struct GpuThumbEntry {
    slot: u32,
    bytes: u64,
    width: u32,
    height: u32,
    #[allow(dead_code)]
    generation: u64,
    last_used: u64,
}

/// Reservation returned by [`GpuThumbLru::prepare_insert`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertPlan {
    /// Presenter slot (`2..=128`) assigned to this upload.
    pub slot: u32,
    /// Offscreen LRU entries that MUST be freed (`Presenter::free_image`) before upload.
    pub evicted: Vec<(AssetId, u32)>,
    /// True if replacing an already-resident slot owned by the same `AssetId`.
    pub reused_existing: bool,
}

/// Pure-Rust byte-budgeted LRU pool managing presenter slots `2..=128`.
pub struct GpuThumbLru {
    budget_bytes: u64,
    used_bytes: u64,
    clock: u64,
    free_slots: Vec<u32>,
    by_asset: HashMap<AssetId, GpuThumbEntry>,
}

impl GpuThumbLru {
    pub fn new(budget_bytes: u64) -> Self {
        let mut free_slots = Vec::with_capacity((THUMB_SLOT_MAX - THUMB_SLOT_MIN + 1) as usize);
        for slot in (THUMB_SLOT_MIN..=THUMB_SLOT_MAX).rev() {
            free_slots.push(slot);
        }
        Self {
            budget_bytes: budget_bytes.max(1),
            used_bytes: 0,
            clock: 0,
            free_slots,
            by_asset: HashMap::new(),
        }
    }

    pub fn with_default_budget() -> Self {
        Self::new(DEFAULT_GPU_THUMB_BUDGET_BYTES)
    }

    pub fn budget_bytes(&self) -> u64 {
        self.budget_bytes
    }

    pub fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    #[cfg(test)]
    pub fn resident_count(&self) -> usize {
        self.by_asset.len()
    }

    #[cfg(test)]
    pub fn contains(&self, id: AssetId) -> bool {
        self.by_asset.contains_key(&id)
    }

    pub fn peek_slot(&self, id: AssetId) -> Option<u32> {
        self.by_asset.get(&id).map(|e| e.slot)
    }

    /// Touch all currently visible resident thumbnails so they stay freshest in LRU order.
    /// `visible_ids` is ordered highest-priority (center on-screen) first, so iterate in
    /// reverse to assign the highest `last_used` ticks to center on-screen cards.
    pub fn touch_visible(&mut self, visible_ids: &[AssetId]) {
        for &id in visible_ids.iter().rev() {
            if self.by_asset.contains_key(&id) {
                let tick = self.next_clock();
                if let Some(entry) = self.by_asset.get_mut(&id) {
                    entry.last_used = tick;
                }
            }
        }
    }

    /// Plan slot allocation and offscreen LRU eviction for `(id, incoming_bytes)`.
    /// Does NOT mutate `id`'s resident entry until [`Self::commit_insert`] succeeds;
    /// evicted entries are removed immediately so the caller frees them BEFORE uploading.
    pub fn prepare_insert(
        &mut self,
        id: AssetId,
        incoming_bytes: u64,
        pinned: &HashSet<AssetId>,
    ) -> Result<InsertPlan, ThumbInsertReject> {
        if incoming_bytes == 0 {
            return Err(ThumbInsertReject::InvalidSize);
        }
        if incoming_bytes > self.budget_bytes {
            return Err(ThumbInsertReject::ExceedsBudget);
        }

        let existing = self.by_asset.get(&id).copied();
        let existing_bytes = existing.map_or(0, |e| e.bytes);
        let need_slot = existing.is_none();

        // Plan evictions without mutating LRU state first so `BudgetPinned` never leaks slots.
        let mut simulated_used = self.used_bytes.saturating_sub(existing_bytes);
        let mut simulated_free = self.free_slots.len();
        let mut evicted_ids: HashSet<AssetId> = HashSet::new();
        let mut victims: Vec<(AssetId, u32, u64)> = Vec::new();

        while (need_slot && simulated_free == 0)
            || simulated_used.saturating_add(incoming_bytes) > self.budget_bytes
        {
            let victim = self
                .by_asset
                .iter()
                .filter(|(aid, _)| {
                    **aid != id && !pinned.contains(aid) && !evicted_ids.contains(aid)
                })
                .min_by_key(|(_, e)| (e.last_used, e.slot))
                .map(|(aid, e)| (*aid, e.slot, e.bytes));

            let Some((vid, vslot, vbytes)) = victim else {
                return Err(ThumbInsertReject::BudgetPinned);
            };
            evicted_ids.insert(vid);
            victims.push((vid, vslot, vbytes));
            simulated_used = simulated_used.saturating_sub(vbytes);
            simulated_free += 1;
        }

        // Commit planned evictions only after confirming the new upload fits.
        let mut evicted = Vec::with_capacity(victims.len());
        for (vid, vslot, vbytes) in victims {
            self.by_asset.remove(&vid);
            self.used_bytes = self.used_bytes.saturating_sub(vbytes);
            self.free_slots.push(vslot);
            evicted.push((vid, vslot));
        }

        if let Some(e) = existing {
            return Ok(InsertPlan {
                slot: e.slot,
                evicted,
                reused_existing: true,
            });
        }

        let slot = self.free_slots.pop().ok_or(ThumbInsertReject::BudgetPinned)?;
        debug_assert!((THUMB_SLOT_MIN..=THUMB_SLOT_MAX).contains(&slot));
        Ok(InsertPlan {
            slot,
            evicted,
            reused_existing: false,
        })
    }

    /// Commit a completed `Presenter::upload_image` for `plan.slot`.
    /// Rejects out-of-range slots (never touches `HERO_IMAGE_SLOT = 1`) and zero-sized images.
    pub fn commit_insert(
        &mut self,
        id: AssetId,
        slot: u32,
        width: u32,
        height: u32,
        generation: u64,
    ) {
        if !(THUMB_SLOT_MIN..=THUMB_SLOT_MAX).contains(&slot) || width == 0 || height == 0 {
            eprintln!(
                "rastra: rejecting invalid thumbnail commit (slot={slot}, {width}x{height})"
            );
            return;
        }
        let bytes = (width as u64)
            .saturating_mul(height as u64)
            .saturating_mul(4);
        self.free_slots.retain(|&s| s != slot);
        let tick = self.next_clock();
        if let Some(prev) = self.by_asset.insert(
            id,
            GpuThumbEntry {
                slot,
                bytes,
                width,
                height,
                generation,
                last_used: tick,
            },
        ) {
            self.used_bytes = self.used_bytes.saturating_sub(prev.bytes);
            if prev.slot != slot
                && (THUMB_SLOT_MIN..=THUMB_SLOT_MAX).contains(&prev.slot)
                && !self.free_slots.contains(&prev.slot)
            {
                self.free_slots.push(prev.slot);
            }
        }
        self.used_bytes = self.used_bytes.saturating_add(bytes);
    }

    /// Return an allocated slot if `Presenter::upload_image` failed.
    pub fn abort_plan(&mut self, plan: &InsertPlan) {
        if !plan.reused_existing
            && (THUMB_SLOT_MIN..=THUMB_SLOT_MAX).contains(&plan.slot)
            && !self.free_slots.contains(&plan.slot)
            && !self.by_asset.values().any(|e| e.slot == plan.slot)
        {
            self.free_slots.push(plan.slot);
        }
    }

    /// Evict a specific `AssetId` (e.g. if removed) and return its freed slot.
    #[allow(dead_code)]
    pub fn remove(&mut self, id: AssetId) -> Option<u32> {
        let e = self.by_asset.remove(&id)?;
        self.used_bytes = self.used_bytes.saturating_sub(e.bytes);
        if (THUMB_SLOT_MIN..=THUMB_SLOT_MAX).contains(&e.slot)
            && !self.free_slots.contains(&e.slot)
        {
            self.free_slots.push(e.slot);
        }
        Some(e.slot)
    }

    /// Trim resident thumbnails in strict LRU order down to `target_bytes`, optionally keeping
    /// one pinned `AssetId` (such as the active selected item when navigating away or minimizing).
    pub fn trim_to_bytes(
        &mut self,
        target_bytes: u64,
        keep: Option<AssetId>,
    ) -> Vec<(AssetId, u32)> {
        let mut evicted = Vec::new();
        while self.used_bytes > target_bytes {
            let victim = self
                .by_asset
                .iter()
                .filter(|(aid, _)| Some(**aid) != keep)
                .min_by_key(|(_, e)| (e.last_used, e.slot))
                .map(|(aid, e)| (*aid, e.slot, e.bytes));
            let Some((vid, vslot, vbytes)) = victim else {
                break;
            };
            self.by_asset.remove(&vid);
            self.used_bytes = self.used_bytes.saturating_sub(vbytes);
            if (THUMB_SLOT_MIN..=THUMB_SLOT_MAX).contains(&vslot)
                && !self.free_slots.contains(&vslot)
            {
                self.free_slots.push(vslot);
            }
            evicted.push((vid, vslot));
        }
        evicted
    }

    /// Clear all cached thumbnail slots (reserving slot `1` untouched).
    #[allow(dead_code)]
    pub fn clear(&mut self) -> Vec<(AssetId, u32)> {
        let out: Vec<(AssetId, u32)> = self.by_asset.drain().map(|(id, e)| (id, e.slot)).collect();
        self.used_bytes = 0;
        self.free_slots.clear();
        for slot in (THUMB_SLOT_MIN..=THUMB_SLOT_MAX).rev() {
            self.free_slots.push(slot);
        }
        out
    }

    #[allow(dead_code)]
    pub fn dimensions_of(&self, id: AssetId) -> Option<(u32, u32)> {
        self.by_asset.get(&id).map(|e| (e.width, e.height))
    }

    fn next_clock(&mut self) -> u64 {
        if self.clock == u64::MAX {
            // Re-baseline LRU freshness on wrap so old entries are not treated as newest.
            self.clock = 0;
            for entry in self.by_asset.values_mut() {
                entry.last_used = 0;
            }
        }
        self.clock = self.clock.wrapping_add(1).max(1);
        self.clock
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_reserves_slot_1_pins_visible_and_enforces_default_budget_and_4mib_trim() {
        assert_eq!(MACOS_GPU_THUMB_BUDGET_BYTES, 20 * 1024 * 1024);
        assert_eq!(WINDOWS_GPU_THUMB_BUDGET_BYTES, 16 * 1024 * 1024);
        assert_eq!(INACTIVE_GPU_THUMB_BUDGET_BYTES, 4 * 1024 * 1024);
        let thumb_bytes = (THUMB_DECODE_W as u64) * (THUMB_DECODE_H as u64) * 4; // 921,600 B
        let mut lru = GpuThumbLru::with_default_budget();
        assert_eq!(lru.budget_bytes(), DEFAULT_GPU_THUMB_BUDGET_BYTES);

        let mut pinned = HashSet::new();
        // Pin first 14 cards as visible (fits inside both 16 MiB Win & 20 MiB Mac budgets).
        for id in 1u64..=14 {
            pinned.insert(id);
            let plan = lru.prepare_insert(id, thumb_bytes, &pinned).expect("fit");
            assert!(plan.slot >= THUMB_SLOT_MIN && plan.slot <= THUMB_SLOT_MAX);
            assert_ne!(plan.slot, HERO_IMAGE_SLOT);
            assert!(plan.evicted.is_empty());
            lru.commit_insert(id, plan.slot, THUMB_DECODE_W, THUMB_DECODE_H, 1);
        }

        // Scroll through 200 offscreen cards: budget must NEVER be exceeded and pinned 1..=14 stay resident.
        let mut total_evicted = 0usize;
        for id in 15u64..=214 {
            let plan = lru.prepare_insert(id, thumb_bytes, &pinned).expect("evict offscreen");
            assert_ne!(plan.slot, HERO_IMAGE_SLOT);
            total_evicted += plan.evicted.len();
            for (eid, eslot) in &plan.evicted {
                assert!(!pinned.contains(eid), "evicted pinned visible card {eid}");
                assert!(*eslot >= THUMB_SLOT_MIN);
            }
            lru.commit_insert(id, plan.slot, THUMB_DECODE_W, THUMB_DECODE_H, 2);
            assert!(
                lru.used_bytes() <= lru.budget_bytes(),
                "GPU budget exceeded: {} > {}",
                lru.used_bytes(),
                lru.budget_bytes()
            );
            assert!(lru.resident_count() <= 127);
        }
        assert!(total_evicted > 120);
        for id in 1u64..=14 {
            assert!(lru.contains(id), "pinned visible card {id} lost");
        }

        // Trim down to 4 MiB on leaving Library / minimize while keeping selected item 1.
        let trimmed = lru.trim_to_bytes(INACTIVE_GPU_THUMB_BUDGET_BYTES, Some(1));
        assert!(!trimmed.is_empty());
        assert!(lru.used_bytes() <= INACTIVE_GPU_THUMB_BUDGET_BYTES);
        assert!(lru.contains(1), "selected item must remain resident across 4 MiB trim");
    }

    #[test]
    fn lru_refuses_to_evict_all_pinned_or_oversized_image() {
        let mut lru = GpuThumbLru::new(1024);
        let mut pinned = HashSet::new();
        pinned.insert(1);
        let p1 = lru.prepare_insert(1, 768, &pinned).expect("fit first");
        lru.commit_insert(1, p1.slot, 16, 12, 1);
        pinned.insert(2);
        assert_eq!(
            lru.prepare_insert(2, 512, &pinned),
            Err(ThumbInsertReject::BudgetPinned)
        );
        assert_eq!(
            lru.prepare_insert(3, 2048, &pinned),
            Err(ThumbInsertReject::ExceedsBudget)
        );
        assert_eq!(
            lru.prepare_insert(3, 0, &pinned),
            Err(ThumbInsertReject::InvalidSize)
        );
    }

    #[test]
    fn lru_budget_pinned_never_mutates_or_leaks_unpinned_slots() {
        let mut lru = GpuThumbLru::new(1024);
        let mut pinned = HashSet::new();
        // Resident 1 (pinned, 512 B) + Resident 2 (unpinned, 256 B) => used 768 B.
        pinned.insert(1);
        let p1 = lru.prepare_insert(1, 512, &pinned).expect("alloc 1");
        lru.commit_insert(1, p1.slot, 16, 8, 1);

        let p2 = lru.prepare_insert(2, 256, &pinned).expect("alloc 2");
        lru.commit_insert(2, p2.slot, 8, 8, 1);

        // Request 768 B while 1 is pinned (512 B): even evicting 2 leaves 512 + 768 = 1280 > 1024.
        let free_before = lru.free_slots.len();
        assert_eq!(
            lru.prepare_insert(3, 768, &pinned),
            Err(ThumbInsertReject::BudgetPinned)
        );
        // State must be completely untouched: no unpinned entry dropped or slot leaked.
        assert_eq!(lru.resident_count(), 2);
        assert_eq!(lru.used_bytes(), 768);
        assert_eq!(lru.free_slots.len(), free_before);
        assert!(lru.contains(1));
        assert!(lru.contains(2));
        assert_eq!(lru.peek_slot(2), Some(p2.slot));
    }

    #[test]
    fn lru_replaces_existing_slot_and_abort_restores_free_list() {
        let mut lru = GpuThumbLru::new(4096);
        let pinned = HashSet::new();
        let p1 = lru.prepare_insert(10, 1024, &pinned).expect("alloc");
        lru.commit_insert(10, p1.slot, 16, 16, 1);
        let p2 = lru.prepare_insert(10, 1024, &pinned).expect("reuse");
        assert!(p2.reused_existing);
        assert_eq!(p2.slot, p1.slot);
        lru.commit_insert(10, p2.slot, 16, 16, 2);
        assert_eq!(lru.used_bytes(), 1024);

        let p3 = lru.prepare_insert(11, 1024, &pinned).expect("alloc 11");
        lru.abort_plan(&p3);
        assert!(!lru.contains(11));
        assert_eq!(lru.used_bytes(), 1024);
    }

    #[test]
    fn touch_visible_keeps_center_cards_fresher_than_overscan() {
        let mut lru = GpuThumbLru::new(2048);
        let empty_pin = HashSet::new();
        for id in [10u64, 20u64] {
            let p = lru.prepare_insert(id, 1024, &empty_pin).expect("fit");
            lru.commit_insert(id, p.slot, 16, 16, 1);
        }
        // priority_ids = [center=10, overscan=20]: center must survive eviction before overscan.
        lru.touch_visible(&[10, 20]);
        let p = lru.prepare_insert(30, 1024, &empty_pin).expect("evict");
        assert_eq!(p.evicted.len(), 1);
        assert_eq!(p.evicted[0].0, 20, "overscan card 20 must be evicted before center card 10");
        assert!(lru.contains(10));
    }

    #[test]
    fn windows_16mib_budget_fits_18_frames_evicts_19th_and_guards_hero_slot() {
        let thumb_bytes = (THUMB_DECODE_W as u64) * (THUMB_DECODE_H as u64) * 4; // 921,600 B
        let mut lru = GpuThumbLru::new(WINDOWS_GPU_THUMB_BUDGET_BYTES);
        let empty_pin = HashSet::new();

        // 18 * 921,600 = 16,588,800 <= 16,777,216 (16 MiB); 19 * 921,600 = 17,510,400 > 16 MiB.
        for id in 1u64..=18 {
            let plan = lru.prepare_insert(id, thumb_bytes, &empty_pin).expect("fit");
            assert!(plan.evicted.is_empty(), "frame {id} should fit inside 16 MiB");
            lru.commit_insert(id, plan.slot, THUMB_DECODE_W, THUMB_DECODE_H, 1);
        }
        assert_eq!(lru.resident_count(), 18);
        assert!(lru.used_bytes() <= WINDOWS_GPU_THUMB_BUDGET_BYTES);

        // 19th frame MUST evict the oldest LRU entry (id=1) while staying <= 16 MiB.
        let p19 = lru.prepare_insert(19, thumb_bytes, &empty_pin).expect("evict 1st");
        assert_eq!(p19.evicted.len(), 1);
        assert_eq!(p19.evicted[0].0, 1);
        lru.commit_insert(19, p19.slot, THUMB_DECODE_W, THUMB_DECODE_H, 1);
        assert_eq!(lru.resident_count(), 18);
        assert!(lru.used_bytes() <= WINDOWS_GPU_THUMB_BUDGET_BYTES);

        // `commit_insert` must refuse HERO_IMAGE_SLOT = 1, slot 0, and zero dimensions.
        let used_before = lru.used_bytes();
        lru.commit_insert(999, HERO_IMAGE_SLOT, THUMB_DECODE_W, THUMB_DECODE_H, 1);
        lru.commit_insert(998, 0, THUMB_DECODE_W, THUMB_DECODE_H, 1);
        lru.commit_insert(997, THUMB_SLOT_MIN, 0, THUMB_DECODE_H, 1);
        assert!(!lru.contains(999));
        assert!(!lru.contains(998));
        assert!(!lru.contains(997));
        assert_eq!(lru.used_bytes(), used_before);

        // `abort_plan` must not return an already-committed active slot into `free_slots`.
        let fake_active_plan = InsertPlan {
            slot: p19.slot,
            evicted: Vec::new(),
            reused_existing: false,
        };
        let free_before = lru.free_slots.len();
        lru.abort_plan(&fake_active_plan);
        assert_eq!(lru.free_slots.len(), free_before);
    }
}
