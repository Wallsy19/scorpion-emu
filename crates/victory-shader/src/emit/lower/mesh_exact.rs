//! A mesh program's own vertex and primitive counts in place of the declared
//! maxima (`VICTORY_MESH_EXACT`, on unless `0`).
//!
//! The console's program asks for its output space once, from its first lane:
//! `s_sendmsg 9` with `m0 = vertices | primitives << 12`, behind a branch that
//! lane alone takes. DXIL has one `SetMeshOutputCounts` that every lane
//! reaches, ahead of every output write. The two numbers are scalars made
//! before that branch, in code every lane runs, so the call goes at the end of
//! the last block ahead of it ([`plan`]). The host then sets up, culls and
//! rasterises what the meshlet holds, not the 64 to 256 of each it declares.
//!
//! D3D12 leaves a write past the counts undefined, so a lane at or past a count
//! writes nothing, and a primitive that names a vertex past it is culled.
//! Programs whose numbers cannot be had in time keep the maxima.
//!
//! From VODKA's `emit/meshexact.rs` (GPL-3.0-or-later), written anew for this
//! tree.

use std::collections::{HashMap, HashSet};

#[cfg(test)]
use super::TEST_MESH_EXACT;
use super::{GS_ALLOC_REQ, Lower};
use super::super::bitcode::{Attr, Bin, V, pred};
use crate::gfx10::{Fields, Operand};
use crate::ir::{Exit, Inst, M0, Program, Reg, Value};

pub(super) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_MESH_EXACT.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MESH_EXACT").is_none_or(|v| v != "0"))
}

/// The block at whose end the counts are made known, and the counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Plan {
    pub block: usize,
    vertices: Value,
    primitives: Value,
}

/// The one-dword scalar operand `k` of `inst`.
fn scalar(inst: &Inst, k: usize) -> Option<Value> {
    let Fields::Sop { src, .. } = &inst.fields else { return None };
    match src.get(k)? {
        &Operand::Scalar { code, dwords: 1 } => inst.read(Reg::S(code)),
        _ => None,
    }
}

/// Where program `p`, which exports in the blocks `exports`, has its counts,
/// or why they cannot be used.
pub(super) fn plan(p: &Program, exports: &HashSet<usize>) -> Result<Plan, &'static str> {
    const SHAPE: &str = "the request's counts are not one or of two scalars";
    let mut made: HashMap<Value, (usize, &Inst)> = HashMap::new();
    let mut requests = Vec::new();
    for (b, block) in p.blocks.iter().enumerate() {
        for inst in &block.insts {
            made.extend(inst.writes.iter().map(|w| (w.1, (b, inst))));
            if inst.name() == "s_sendmsg" && matches!(inst.fields, Fields::Sopp { imm } if imm & 0xF == GS_ALLOC_REQ) {
                requests.push((b, inst));
            }
        }
    }
    let &[(request, message)] = &requests[..] else {
        return Err("not one request");
    };
    let through_moves = |mut v: Value| {
        // (SSA: a chain of moves ends.)
        while let Some((_, inst)) = made.get(&v)
            && inst.name() == "s_mov_b32"
            && let Some(from) = scalar(inst, 0)
        {
            v = from;
        }
        v
    };
    let m0 = through_moves(message.read(Reg::S(M0)).ok_or(SHAPE)?);
    let &(_, or) = made.get(&m0).filter(|(_, i)| i.name() == "s_or_b32").ok_or(SHAPE)?;
    let sides = [scalar(or, 0).ok_or(SHAPE)?, scalar(or, 1).ok_or(SHAPE)?].map(through_moves);
    // The primitives are the side shifted by 12 (inline constant 140).
    let shifted = |v: Value| {
        let &(_, inst) = made.get(&v).filter(|(_, i)| i.name() == "s_lshl_b32")?;
        let Fields::Sop { src, .. } = &inst.fields else { return None };
        matches!(src.get(1), Some(Operand::Const(140) | Operand::Literal(12)))
            .then(|| scalar(inst, 0))
            .flatten()
            .map(through_moves)
    };
    let (vertices, primitives) = match sides.map(shifted) {
        [None, Some(primitives)] => (sides[0], primitives),
        [Some(primitives), None] => (sides[1], primitives),
        _ => return Err(SHAPE),
    };
    if [vertices, primitives].iter().any(|v| {
        made.get(v).is_some_and(|at| at.0 == request) || p.blocks[request].phis.iter().any(|phi| phi.value == *v)
    }) {
        return Err("counts made by the lane that asks");
    }
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (n, &b) in order.iter().enumerate() {
        index[b] = n;
    }
    let block = crate::ir::idoms(&p.blocks, &order, &index)[request];
    if block == usize::MAX || block == request {
        return Err("the request is not behind a branch");
    }
    // What runs without passing `block`: no export, no end of the program.
    let around = reached(p, &[order[0]], block);
    if exports.contains(&block) || exports.iter().any(|&e| around[e]) {
        return Err("an export ahead of the counts");
    }
    if (0..p.blocks.len()).any(|b| around[b] && matches!(p.blocks[b].exit, Exit::End | Exit::Indirect)) {
        return Err("lanes that end ahead of the counts");
    }
    // Once a lane: not from itself again.
    let next = p.blocks[block].exit.successors();
    let again = reached(p, &next, usize::MAX);
    if again[block] {
        return Err("the counts are in a loop");
    }
    Ok(Plan { block, vertices, primitives })
}

/// The blocks reached from `from`, itself included, without entering `avoid`.
fn reached(p: &Program, from: &[usize], avoid: usize) -> Vec<bool> {
    let mut seen = vec![false; p.blocks.len()];
    let mut work: Vec<usize> = from.to_vec();
    while let Some(b) = work.pop() {
        if b != avoid && !std::mem::replace(&mut seen[b], true) {
            work.extend(p.blocks[b].exit.successors());
        }
    }
    seen
}

impl Lower<'_> {
    /// At the end of the plan's block: gives the host the program's counts (no
    /// more than declared) and culls that many primitives, before any lane
    /// exports its own.
    pub(super) fn mesh_counts_at(&mut self) {
        let (Some(plan), Some(mesh)) = (self.mesh_plan, self.s.mesh) else {
            return;
        };
        let void = self.s.t.void;
        let most = [mesh.max_vertices, mesh.max_primitives].map(|n| self.s.m.i32(n));
        let own = match (self.i32_of(plan.vertices), self.i32_of(plan.primitives)) {
            (Ok(v), Ok(p)) => Some([v, p]),
            // Nothing to take: the maxima, called here for want of an earlier call.
            _ => None,
        };
        let c = self.cur;
        let [v, p] = match own {
            Some(own) => std::array::from_fn(|k| {
                let fits = self.s.m.cmp(c, pred::IULT, own[k], most[k]);
                self.s.m.select(c, fits, own[k], most[k])
            }),
            None => most,
        };
        self.s.op(c, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[v, p]);
        self.mesh_counts = own.map(|_| (v, p));
        self.mesh_cull_all(mesh, p, own.is_some());
    }

    /// `guard` and, with the program's own counts, whether lane `flat` has a
    /// vertex (or primitive) within them.
    pub(super) fn mesh_within(&mut self, flat: V, primitive: bool, guard: Option<V>) -> Option<V> {
        let Some((v, p)) = self.mesh_counts else { return guard };
        let within = self.s.m.cmp(self.cur, pred::IULT, flat, if primitive { p } else { v });
        Some(match guard {
            Some(guard) => self.s.m.bin(self.cur, Bin::And, guard, within),
            None => within,
        })
    }
}
