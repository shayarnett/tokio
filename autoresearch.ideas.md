# Autoresearch Ideas: Reduce Tokio Task Allocations

## Allocation reduction (largely solved — 0 allocs/task in steady state)
- ~~Thread-local cell cache~~ ✅ DONE
- ~~MRU fast-path~~ ✅ DONE
- ~~Static Layout::new~~ ✅ DONE
- **Size-class bucketing**: Round up to power-of-2 size classes. Allows reuse across similar-sized futures. Currently exact-match only — if two future types differ by a few bytes, no reuse.

## Throughput (active focus)
- **Reduce counting allocator overhead**: The global CountingAlloc wrapper adds an atomic load on every alloc/dealloc even when counting is disabled. This inflates ALL timing numbers. Consider making the bench more precise.
- **Reduce OwnedTasks sharded list overhead on current_thread**: bind/release each lock a mutex. For current_thread (no contention), could use try_lock or a lighter mechanism.
- **Skip queue_depth metric store**: 2 Relaxed atomic stores per task (push + pop). Could be cfg-gated.
- **Reduce TLS round-trips in cell cache**: `CACHE.with(...)` closure dispatch on every alloc/dealloc. Consider caching the pointer in a raw thread-local.

## Lower priority
- Adaptive cache sizing (complex, diminishing returns)
- Per-runtime cache (complex synchronization for multi-thread)
- Batch alloc/dealloc (only helps cold-start, not steady state)
