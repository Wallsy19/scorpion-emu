//! Constant buffers of descriptor tables read through root descriptors of
//! their own (`VICTORY_DIRECT_CBV=0`: every one through the view heap).
//!
//! A table's constant buffer is otherwise `ResourceDescriptorHeap[table + n]`:
//! the card fetches the descriptor, then the bytes. The ones a program reads
//! most at fixed places are bound as root constant buffers instead, which the
//! host fills in from the title's table at each draw.
//!
//! The idea, and scoring by uses and loop depth under a root signature budget,
//! are from the "promoted bindings" of VODKA 0.7.2 (after Whiskey v0.1.1 by
//! frizzynero); this is written anew for this translator and its tables.

use std::collections::HashMap;

use super::super::shader::TableCbv;
use super::Parts;
use crate::gfx10::{Fields, NULL, Operand};
use crate::native::{HwStage, ResourceType, RootType};
use crate::resource::{Address, Role, Site, Source};

/// The first register (`b<n>` in `ROOT_CBV_SPACE`) of these buffers: past
/// every root parameter a title can have (a root signature holds 64 dwords).
pub(super) const FIRST: u8 = 128;

/// The most a program gets.
const MOST: usize = 8;

/// The root signature's dwords one stage may come to with them: the host's 64,
/// or half for a stage that shares them with another.
fn budget(stage: HwStage) -> u32 {
    if stage == HwStage::Cs { 64 } else { 32 }
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`on`] (off, so that the other tests find
    /// their tables' constant buffers in the heap).
    pub(in crate::emit) static TEST_DIRECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn on() -> bool {
    #[cfg(test)]
    return TEST_DIRECT.get();
    #[cfg(not(test))]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VICTORY_DIRECT_CBV").is_none_or(|v| v != "0"))
    }
}

/// Which loads read through which register, and what each register is.
#[derive(Default)]
pub(super) struct Direct {
    pub loads: HashMap<Site, u8>,
    pub cbvs: Vec<TableCbv>,
}

/// The bytes `s_buffer_load_dword*` at fixed place reads up to; `None` for any
/// other instruction or a computed place.
fn fixed_end(name: &str, fields: &Fields) -> Option<u32> {
    let Fields::Smem { offset, soffset, .. } = fields else {
        return None;
    };
    let count = match name.strip_prefix("s_buffer_load_dword")? {
        "" => 1,
        "x2" => 2,
        "x4" => 4,
        "x8" => 8,
        "x16" => 16,
        _ => return None,
    };
    if !matches!(soffset, Operand::Scalar { code: NULL, .. }) {
        return None;
    }
    let end = u32::try_from(*offset).ok()?.checked_add(4 * count)?;
    (end <= 1 << 16).then_some(end)
}

/// How many loops each block lies in, by the back edges of the reverse
/// postorder (exact for the title's reducible code; only a weight here).
fn loop_depths(p: &crate::ir::Program) -> Vec<u32> {
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut place = vec![usize::MAX; p.blocks.len()];
    for (n, &b) in order.iter().enumerate() {
        place[b] = n;
    }
    let mut depth = vec![0; p.blocks.len()];
    for &head in &order {
        let last = p.blocks[head]
            .preds
            .iter()
            .map(|&q| place[q])
            .filter(|&q| q != usize::MAX && q >= place[head])
            .max();
        if let Some(last) = last {
            for &b in &order[place[head]..=last] {
                depth[b] += 1;
            }
        }
    }
    depth
}

pub(super) fn plan(x: &Parts) -> Direct {
    if !on() || super::super::shader::constants_raw() || crate::spill::is_spilled(x.native) {
        return Direct::default();
    }
    let scalar: HashMap<Site, Address> = x.res.scalar.iter().copied().collect();
    let depth = loop_depths(x.p);
    struct Found {
        cbv: TableCbv,
        score: u64,
        loads: Vec<Site>,
    }
    let mut found: Vec<Found> = Vec::new();
    for d in x.res.descriptors.iter().filter(|d| d.role != Role::Sampler) {
        let site = d.site;
        let Source::Loaded { load, first } = &d.source else {
            continue;
        };
        if x.res.waterfall.loads.contains(load) {
            continue;
        }
        let inst = &x.p.blocks[site.0].insts[site.1];
        let Some(end) = fixed_end(inst.name(), &inst.fields) else {
            continue;
        };
        let Some(a) = scalar.get(load).filter(|a| a.dynamic.is_none() && a.dynamic2.is_none()) else {
            continue;
        };
        let Some(rp) = x.native.layout.get(a.param).filter(|rp| rp.root == RootType::Table) else {
            continue;
        };
        let dword = a.offset / 4 + u32::from(*first);
        // Exactly a constant buffer the program's own list names there: what
        // lies past the named entries the host may not have a view for.
        let named = x.native.used.iter().any(|u| {
            u.root == RootType::Table
                && u.user_data == rp.user_data
                && u.table_offset_dwords == dword
                && u.kind == ResourceType::Cbv
        });
        if !named || !a.offset.is_multiple_of(4) || !dword.is_multiple_of(8) {
            continue;
        }
        let score = 8u64.pow(depth[site.0].min(3));
        match found.iter_mut().find(|f| (f.cbv.table, f.cbv.dword) == (rp.slot, dword)) {
            Some(f) => {
                f.score += score;
                f.cbv.bytes = f.cbv.bytes.max(end);
                f.loads.push(site);
            }
            None => found.push(Found {
                cbv: TableCbv { register: 0, table: rp.slot, dword, bytes: end },
                score,
                loads: vec![site],
            }),
        }
    }
    // (By place where the scores are equal, so a program always comes out the same.)
    found.sort_by_key(|f| (std::cmp::Reverse(f.score), f.cbv.table, f.cbv.dword));
    // What the stage's own parameters may take: its user data, the dwords the
    // host adds to it (at most a row), and two for each root view.
    let user = x.native.layout.iter().map(|e| u32::from(e.user_data) + e.sgprs).max().unwrap_or(0);
    let views = x.native.layout.iter().filter(|e| e.root == RootType::Descriptor).count() as u32;
    let own = user.next_multiple_of(4) + 4 + 2 * views;
    let room = (budget(x.native.stage).saturating_sub(own) / 2) as usize;
    let mut direct = Direct::default();
    for (n, f) in found.into_iter().take(room.min(MOST)).enumerate() {
        let register = FIRST + n as u8;
        // (Whole rows are read.)
        let bytes = f.cbv.bytes.next_multiple_of(16);
        direct.cbvs.push(TableCbv { register, bytes, ..f.cbv });
        direct.loads.extend(f.loads.into_iter().map(|site| (site, register)));
    }
    direct
}
