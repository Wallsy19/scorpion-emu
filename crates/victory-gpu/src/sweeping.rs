//! Bounds the submitting thread's texture and slot eviction walks when asked.
//!
//! The table is walked in address order from a cursor. A completed slice
//! advances it; reaching the end wraps it, so entries after a busy slice are
//! revisited on the next sweep. `VICTORY_SWEEP_BOUNDED=1` enables the cap;
//! unset or `0` preserves the fork's existing walk. Ported from MahanYTT/
//! VIctory-MA commit 6d4ae9d6b (upstream PR #3858, GPL-3.0-or-later).

/// Maximum entries of the title texture table looked at in one bounded pass.
pub(crate) const PART: usize = 8192;

/// Whether to cap the submitting thread's texture and slot eviction walks.
#[cfg(windows)]
pub(crate) fn bounded() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SWEEP_BOUNDED").is_some_and(|v| v == "1"))
}
