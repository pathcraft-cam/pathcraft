//! Strategy plans kept between commands (M2e.13, architecture §9 "Reuse"): when a command plans
//! a setup again ([`crate::pipeline::generate`], under `job.run`, `toolpath.generate`,
//! `sim.render_png` and `sim.stock`) and the whole run cannot be reused ([`crate::reuse`]), each
//! operation whose strategy inputs are those of a plan the session made takes that plan instead
//! of planning again. Linking, the post and the oracle still run on the whole program.
//!
//! **What the key covers.** Everything a strategy reads: `strategy::plan` reads the operation's
//! kind and its [`Context`], nothing else. The key is a SHA-256 over
//! * the kind, as `Debug` text (every field, defaults too, every number exactly; JSON leaves
//!   defaults out);
//! * every field of the `Context` the pipeline resolves from the job before planning
//!   ([`key`] destructures it, so a new field does not compile until the key covers it): the
//!   operation's and the setup's pointers (the locations of the plan's diagnostics), the
//!   resolved tool, the tool-axis policy, the stock and the WCS origin in the workpiece frame,
//!   the part's top, the heights, `safe_z` (from the clearance and the fixtures), the
//!   selection, the lead and helix-entry flags;
//! * for `planar` and `solid`, which the pipeline sets from the operation's part: that part as
//!   the job states it (every field: its file's `sha256`, which the pipeline has just checked
//!   against the file, its format, units and transform), the file's resolved path and the
//!   placements of the part's instances in the setup, in order; the part in the workpiece
//!   frame follows from them and the WCS origin above;
//! * for `material`, given only to an operation that reads it
//!   ([`pathcraft_strategy::reads_material`]): the keys of every enabled operation before it in
//!   the setup, in order. The material is the stock and those operations' cuts (their pointers,
//!   tools and plans), each a function of its key;
//! * not `cancel`: a token changes no result (§10), and a cancelled plan is never kept.
//!
//! The machine, the operation's feeds and linking options beyond the lead and helix flags, and
//! everything after the strategy are not in it: no strategy reads them. Strategies are
//! deterministic and independent of the thread count (§10, M2e.12), so a kept plan is the one
//! a fresh planning gives, diagnostics included.
//!
//! **What is kept.** Only plans that succeeded and were not interrupted: an error (a
//! `cancelled` one too) is never kept, and a plan is kept only when the command's token is
//! still unset after it. Plans of operations finished before a cancel stay (the exception to
//! "a cancelled command changes nothing", §9 "Cancellation"); they change no result.
//!
//! **Bound.** At most [`MAX_PLANS`] plans and about [`MAX_BYTES`] of chains; the least recently
//! used goes first, and a plan larger than the byte bound is not kept. The cache sits behind a
//! `Mutex` because the pipeline plans through `&Ctx`; a poisoned lock (a panic while it was
//! held, caught by the front end's guard) is a miss, never a stale plan. Plans are shared
//! (`Arc`), never copied.

use pathcraft_job::OpKind;
use pathcraft_job::Part;
use pathcraft_strategy::Context;
use pathcraft_strategy::Plan;
use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;

/// The most plans kept.
pub const MAX_PLANS: usize = 64;
/// About the most bytes of chains kept.
pub const MAX_BYTES: usize = 256 << 20;

/// The SHA-256 of everything one operation's strategy reads.
pub(crate) type Key = [u8; 32];

/// The operation's part as the strategy's `planar` and `solid` come from it: the part as the
/// job states it and its file's resolved path.
pub(crate) struct PartSource<'a> {
    pub path: &'a str,
    pub part: &'a Part,
    /// The placements of the part's instances in the setup, in order (`crate::nesting`);
    /// empty when the part is machined where it lies.
    pub placements: Vec<pathcraft_job::Placement>,
}

/// Appends `bytes` with its length first, so no two field sequences give the same stream.
fn field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// The key of planning `kind` in `c`, the context `Context::from_job` resolved (before the
/// pipeline sets `planar`, `solid` and `material`): `part` is the operation's part, if it has
/// one; `onto` the 3D part an engraving is projected onto (M5.14); `earlier` the keys of the
/// enabled operations before it in the setup when it reads the in-process material, `None`
/// when it does not (it is then planned without one).
pub(crate) fn key(
    kind: &OpKind,
    c: &Context,
    part: Option<&PartSource<'_>>,
    onto: Option<&PartSource<'_>>,
    earlier: Option<&[Key]>,
    // Engraved text (D78) and the SHA-256 of its font file, if it read.
    text: Option<(&pathcraft_job::Text, Option<&str>)>,
) -> Key {
    // Every field by name: a field added to `Context` does not compile until it is covered.
    let Context {
        op_pointer,
        setup_pointer,
        tool,
        tool_axis,
        stock,
        wcs_origin,
        part_top,
        heights,
        safe_z,
        // From the part: in `part`, with `wcs_origin`.
        planar: _,
        solid: _,
        // From the part's file (in `part`) and the selection (`select`).
        faces: _,
        // From the part's file (in `part`), the selection (`select`) and `heights`.
        thread_faces: _,
        // From the part's file (in `part`) and the selection (`select`).
        part_edges: _,
        // From the earlier operations: in `earlier`.
        material: _,
        // Changes no result; a cancelled plan is never kept.
        cancel: _,
        select,
        wants_leads,
        helix_r,
        keep_down,
        fixtures,
        feed_cap,
    } = c;
    let mut s = Vec::new();
    field(&mut s, b"pathcraft.plan/1");
    // `Debug` prints every field and every number exactly (`-0.0` too).
    field(&mut s, format!("{kind:?}").as_bytes());
    field(&mut s, op_pointer.as_bytes());
    field(&mut s, setup_pointer.as_bytes());
    field(&mut s, format!("{tool:?}").as_bytes());
    field(&mut s, format!("{tool_axis:?}").as_bytes());
    field(&mut s, format!("{stock:?}").as_bytes());
    field(&mut s, format!("{wcs_origin:?}").as_bytes());
    field(&mut s, format!("{part_top:?}").as_bytes());
    field(&mut s, format!("{heights:?}").as_bytes());
    field(&mut s, format!("{safe_z:?}").as_bytes());
    field(&mut s, format!("{select:?}").as_bytes());
    field(&mut s, format!("{wants_leads:?}").as_bytes());
    field(&mut s, format!("{helix_r:?}").as_bytes());
    field(&mut s, format!("{keep_down:?}").as_bytes());
    field(&mut s, format!("{fixtures:?}").as_bytes());
    field(&mut s, format!("{feed_cap:?}").as_bytes());
    if let Some((t, font)) = text {
        field(&mut s, b"text");
        field(&mut s, format!("{t:?}").as_bytes());
        field(&mut s, font.unwrap_or("no font").as_bytes());
    }
    match part {
        Some(p) => {
            field(&mut s, b"part");
            field(&mut s, p.path.as_bytes());
            field(&mut s, format!("{:?}", p.part).as_bytes());
            field(&mut s, format!("{:?}", p.placements).as_bytes());
        }
        None => field(&mut s, b"no part"),
    }
    if let Some(p) = onto {
        field(&mut s, b"onto");
        field(&mut s, p.path.as_bytes());
        field(&mut s, format!("{:?}", p.part).as_bytes());
        field(&mut s, format!("{:?}", p.placements).as_bytes());
    }
    match earlier {
        Some(keys) => {
            field(&mut s, b"material");
            field(&mut s, &(keys.len() as u64).to_le_bytes());
            for k in keys {
                field(&mut s, k);
            }
        }
        None => field(&mut s, b"no material"),
    }
    crate::sha256::digest(&s)
}

struct Entry {
    key: Key,
    plan: Arc<Plan>,
    bytes: usize,
}

#[derive(Default)]
struct Inner {
    /// Least recently used first.
    entries: VecDeque<Entry>,
    /// Operations planned (cache misses) in this session.
    planned: u64,
}

/// The session's strategy plans.
#[derive(Default)]
pub struct Plans {
    inner: Mutex<Inner>,
}

impl fmt::Debug for Plans {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("Plans");
        if let Ok(inner) = self.inner.lock() {
            d.field("kept", &inner.entries.len())
                .field("planned", &inner.planned);
        }
        d.finish()
    }
}

/// About how many bytes `plan` holds.
fn size_of(plan: &Plan) -> usize {
    let chains = plan.toolpath.chains.iter().fold(0usize, |n, ch| {
        n.saturating_add(std::mem::size_of_val(ch))
            .saturating_add(ch.points.len().saturating_mul(24))
            .saturating_add(
                ch.bends
                    .len()
                    .saturating_mul(std::mem::size_of::<pathcraft_strategy::Bend>()),
            )
            .saturating_add(ch.feed_scale.len().saturating_mul(8))
            .saturating_add(ch.power.len().saturating_mul(8))
    });
    plan.diagnostics.iter().fold(chains, |n, d| {
        n.saturating_add(std::mem::size_of_val(d))
            .saturating_add(d.message.len())
            .saturating_add(d.pointer.len())
    })
}

impl Plans {
    /// The kept plan for `key`, marked most recently used; `None` counts a planning.
    pub(crate) fn get(&self, key: &Key) -> Option<Arc<Plan>> {
        let Ok(mut inner) = self.inner.lock() else {
            return None;
        };
        match inner.entries.iter().position(|e| e.key == *key) {
            Some(i) => {
                let e = inner.entries.remove(i)?;
                let hit = Arc::clone(&e.plan);
                inner.entries.push_back(e);
                Some(hit)
            }
            None => {
                inner.planned = inner.planned.saturating_add(1);
                None
            }
        }
    }

    /// Whether a plan for `key` is kept (M2g.3, `pipeline::plan_states`): no planning counted,
    /// and the order of use unchanged. A poisoned lock holds nothing.
    pub(crate) fn holds(&self, key: &Key) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| inner.entries.iter().any(|e| e.key == *key))
    }

    /// Keeps a finished plan, dropping the least recently used beyond the bounds.
    pub(crate) fn insert(&self, key: Key, plan: &Arc<Plan>) {
        self.insert_within(key, plan, MAX_PLANS, MAX_BYTES);
    }

    /// [`Plans::insert`] with the bounds given (the tests' small ones).
    fn insert_within(&self, key: Key, plan: &Arc<Plan>, max_plans: usize, max_bytes: usize) {
        let bytes = size_of(plan);
        if bytes > max_bytes || max_plans == 0 {
            return;
        }
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        inner.entries.retain(|e| e.key != key);
        let mut total = inner
            .entries
            .iter()
            .fold(bytes, |n, e| n.saturating_add(e.bytes));
        while inner.entries.len() >= max_plans || total > max_bytes {
            let Some(old) = inner.entries.pop_front() else {
                break;
            };
            total = total.saturating_sub(old.bytes);
        }
        inner.entries.push_back(Entry {
            key,
            plan: Arc::clone(plan),
            bytes,
        });
    }

    /// How many operations this session planned (the rest took a kept plan).
    pub fn planned(&self) -> u64 {
        self.inner.lock().map_or(0, |i| i.planned)
    }

    /// How many plans are kept.
    pub fn len(&self) -> usize {
        self.inner.lock().map_or(0, |i| i.entries.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// About how many bytes the kept plans hold.
    pub fn bytes(&self) -> usize {
        self.inner.lock().map_or(0, |i| {
            i.entries.iter().fold(0, |n, e| n.saturating_add(e.bytes))
        })
    }
}

#[cfg(test)]
#[path = "plan_cache_tests.rs"]
mod tests;
