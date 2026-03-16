# Autoresearch Ideas: Reduce Tokio Task Allocations

## Promising but complex
- **Adaptive cache sizing**: Instead of fixed 16384 cap, use a watermark that grows/shrinks based on recent allocation patterns. Prevents memory waste during idle periods.
- **Size-class bucketing**: Instead of exact match on layout, round up to power-of-2 size classes. Allows reuse across similar-sized futures.
- **Per-runtime cache instead of per-thread**: Move the cache to the runtime scheduler so tasks spawned from one thread can reuse memory freed on another. More complex synchronization.
- **Inline small tasks**: For futures under 64 bytes, inline them in a pre-allocated ring buffer instead of individual heap allocs.
- **Cache pre-warming**: When a runtime starts, pre-allocate N task cells based on configured worker count.
- **Batch alloc/dealloc**: When cache runs out, allocate a slab of N cells at once rather than one-at-a-time Box::new fallback.

## Telemetry (from user spec)
- Phase/epoch tagging for cross-await survival analysis
- Sampling allocator wrapper with per-phase metrics
- Pool hit/miss metrics for future buffer/channel optimization
