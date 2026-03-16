# Autoresearch: Reduce Tokio Task Allocations

## Objective
Reduce the number of heap allocations in Tokio's task spawn/run lifecycle. Each `tokio::spawn()` currently allocates a `Box<Cell<T, S>>` — one heap allocation per task. The goal is to minimize total allocations across spawn, poll, yield, and completion paths.

## Metrics
- **Primary**: `total_allocs` (count, lower is better) — total allocations across 3 benchmark scenarios (10k tasks each)
- **Secondary**: `total_us` (wall-clock µs), `allocs_per_task_trivial`, `allocs_per_task_yield`, `allocs_per_task_mt`, per-benchmark allocs/bytes/time

## How to Run
`./autoresearch.sh` — outputs `METRIC name=number` lines.

## Files in Scope
- `tokio/src/runtime/task/core.rs` — Cell/Header/Core/Trailer structs, task allocation via `Box::new(Cell{...})`
- `tokio/src/runtime/task/raw.rs` — RawTask, vtable, `new()` calls `Box::into_raw(Cell::new(...))`
- `tokio/src/runtime/task/harness.rs` — Harness: poll/complete/dealloc lifecycle
- `tokio/src/runtime/task/mod.rs` — Task/Notified/UnownedTask types, `new_task()` constructor
- `tokio/src/runtime/task/state.rs` — State machine for task lifecycle
- `tokio/src/runtime/task/waker.rs` — Waker construction
- `tokio/src/runtime/task/join.rs` — JoinHandle
- `tokio/src/runtime/task/list.rs` — OwnedTasks/LocalOwnedTasks
- `tokio/src/runtime/scheduler/` — Scheduler implementations
- `benches/alloc_bench.rs` — The allocation-counting benchmark

## Off Limits
- Public API surface — no breaking changes
- Tests must still pass (`cargo test -p tokio --lib`)
- No new external dependencies for the core tokio crate

## Constraints
- Must maintain Send/Sync safety guarantees
- Task ref-counting semantics must be preserved
- Cache-line alignment of Cell must be maintained
- No unsafe code additions without clear justification

## Architecture Notes
### Current allocation path
1. `tokio::spawn(future)` → `new_task()` in `task/mod.rs`
2. `RawTask::new::<T, S>()` in `raw.rs`
3. `Box::into_raw(Cell::<T, S>::new(...))` — **one heap alloc per task**
4. Returns `(Task, Notified, JoinHandle)` — all views of same allocation

### Key structures (on x86_64)
- `Header`: state(AtomicUsize) + queue_next + vtable ptr + owner_id → ≤64 bytes
- `Core<T, S>`: scheduler + task_id + stage(future/output) — size depends on T, S
- `Trailer`: linked list pointers + waker + hooks
- `Cell<T, S>`: Header + Core + Trailer, aligned to 128 bytes (cache line)

### Optimization vectors
1. **Slab/arena allocator for tasks** — pre-allocate task slots, reuse without global alloc
2. **Inline small futures** — avoid heap alloc for tiny futures (e.g., `async {}`)
3. **Task recycling** — reuse deallocated Cell memory for new tasks of same/similar size
4. **Reduce per-task overhead** — smaller Header, fewer indirections
5. **Batch allocation** — allocate multiple task cells at once
6. **JoinHandle optimization** — lazy allocation of join waker storage

## What's Been Tried

### ✅ Thread-local cell cache (MAJOR WIN)
- Added `cell_cache.rs` module with per-thread, per-size-class memory recycling
- Task Cell memory is returned to cache on dealloc instead of freed
- New tasks check cache before going to global allocator
- Result: 30,008 → 5 total allocs (-99.98%). Zero allocs per task in steady state.
- Remaining 5 allocs are cache infrastructure (Vec growth on first use)

### Key findings
- Tokio's internal task hot path is already nearly allocation-free (1 Box::new per task Cell)
- The cell cache eliminates that single allocation in steady state
- `Box::pin(future)` at spawn entry points is an ADDITIONAL allocation for large futures (>2KB debug, >16KB release) — this dominates in production callback handler patterns
- The poll → complete → dealloc cycle costs ~12.7ns per trivial task (current_thread)
- Atomic state transitions and thread-local accesses are the remaining hot-path costs
- Multi-thread scheduler is ~3x slower than current_thread for trivial tasks (cross-thread sync)

### MRU fast-path in cell cache
- Added most-recently-used size class tracking to avoid linear search
- Marginal improvement (~0.7%) for single-type-task workloads

### Static Layout::new in dealloc 
- Use compile-time `Layout::new::<Cell<T,S>>()` instead of runtime `Layout::for_value()`
- mt_trivial improved 1647→1526µs (-7.3%)

### ✅ Bypass Box abstraction in Cell::new
- Return `*mut Cell<T,S>` instead of `Box<Cell<T,S>>`, skip Box::from_raw → Box::into_raw round-trip
- 5108→4391µs (-14%)

### ✅ Selective drop_in_place in dealloc
- Only drop scheduler (Arc), stage, and hooks — skip trivial Header/Trailer fields
- 4585→4475µs (-2.4%)

### SoA cache layout — DISCARDED
- Tried struct-of-arrays layout for cache data. No throughput benefit.

### Field-by-field write — DISCARDED
- Writing Cell fields directly to cached memory (avoiding stack copy). Within noise.

### Vec pre-alloc in cache — DISCARDED
- Pre-allocating Vec capacity for cache ptrs. Cold-start-only, no steady-state benefit.

### Remaining throughput bottlenecks (cannot easily optimize further)
- **Atomic state transitions**: ~6 atomics per task lifecycle (correctness requirement)
- **TLS accesses**: scheduler, task ID, coop budget, cell cache — ~5-7 per cycle
- **Sharded list lock**: OwnedTasks.bind/release (needed for remote spawn)
- **panic::catch_unwind**: 3 in complete(), 2 in poll_future()
- **Coop budget**: JoinHandle.poll does TLS budget check per poll
- **Queue depth metrics**: AtomicUsize::store on every push/pop

## Telemetry Report: Arena Suitability Analysis

### Cross-Await Survival

**Task Cell memory**: Lives across awaits (holds future state machine). Cross-await survival = 100%. NOT an arena candidate. BUT the cell cache provides arena-like recycling.

**Benchmark results** (30k tasks across 4 scenarios):

| Metric | No cache | With cache | Change |
|--------|----------|------------|--------|
| total_allocs | 30,008 | 10 | -99.97% |
| bytes (trivial) | 1,360,000 | 0 | -100% |
| bytes (yield) | 2,641,984 | 1,984 | -99.9% |
| allocs/task | 1.00 | 0.00 | -100% |
| total_us | 5,620 | 4,475 | -20.4% |
| ct_trivial_us | 768 | 652 | -15.1% |
| ct_yield_us | 1,058 | 909 | -14.1% |
| mt_trivial_us | 2,045 | 1,421 | -30.5% |
| ct_handler_us | 1,750 | 1,493 | -14.7% |

### Decision Matrix
| Pattern | Strategy | Rationale |
|---------|----------|-----------|
| Repeated task spawning | **Cell cache** | Zero-alloc steady state |
| Large futures (>16KB) | Box::pin + cache | Box::pin separate, Cell cached |
| Callback handlers | Avoid Box::pin | Biggest real-world alloc source |
| Cross-await buffers | **Owned** | Must survive await boundaries |
| Parse/format (no await) | **Arena** | If ≥90% bytes don't cross await |
