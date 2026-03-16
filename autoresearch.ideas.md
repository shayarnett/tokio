# Autoresearch Ideas: Reduce Tokio Task Allocations

## Done
- ~~Thread-local cell cache~~ ✅ (99.97% alloc reduction)
- ~~MRU fast-path~~ ✅
- ~~Static Layout::new~~ ✅
- ~~Bypass Box abstraction~~ ✅ (-14% throughput)
- ~~Selective drop_in_place~~ ✅ (-2.4% throughput)

## Remaining throughput ideas (diminishing returns territory)
- **Size-class bucketing**: Round to power-of-2 sizes for cross-type reuse. Won't help throughput but makes cache more robust for mixed workloads.
- **Reduce scheduler Arc clone/drop**: Each task clones Arc<Handle> on spawn, drops on dealloc. 2 atomics per task. Would require scheduler lifetime guarantee instead of Arc.
- **Merge state transitions**: e.g. combine transition_to_terminal + ref_dec. High risk for correctness.
- **Skip TaskIdGuard for trivial tasks**: 2 TLS accesses per poll. Requires compile-time or runtime detection.

## Not worth pursuing
- ~~SoA cache layout~~ — no benefit
- ~~Field-by-field write~~ — LLVM handles it
- ~~Vec pre-alloc in cache~~ — cold-start only
- Counting allocator overhead — negligible (~1 cycle per alloc)
- Adaptive cache sizing — complex, diminishing returns
