//! Allocation-counting benchmark for task spawn/run cycles.
//! Measures both allocation count and wall-clock time.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

/// Counting allocator that wraps System.
struct CountingAlloc;

static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static DEALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static DEALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static COUNTING_ENABLED: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if COUNTING_ENABLED.load(Ordering::Relaxed) != 0 {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if COUNTING_ENABLED.load(Ordering::Relaxed) != 0 {
            DEALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            DEALLOC_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GA: CountingAlloc = CountingAlloc;

fn reset_counters() {
    ALLOC_COUNT.store(0, Ordering::Relaxed);
    ALLOC_BYTES.store(0, Ordering::Relaxed);
    DEALLOC_COUNT.store(0, Ordering::Relaxed);
    DEALLOC_BYTES.store(0, Ordering::Relaxed);
}

fn enable_counting() {
    COUNTING_ENABLED.store(1, Ordering::Release);
}

fn disable_counting() {
    COUNTING_ENABLED.store(0, Ordering::Release);
}

fn read_counters() -> (u64, u64, u64, u64) {
    (
        ALLOC_COUNT.load(Ordering::Relaxed),
        ALLOC_BYTES.load(Ordering::Relaxed),
        DEALLOC_COUNT.load(Ordering::Relaxed),
        DEALLOC_BYTES.load(Ordering::Relaxed),
    )
}

const NUM_TASKS: usize = 10_000;
const WARMUP_ITERS: usize = 10;
const BENCH_ITERS: usize = 50;

async fn trivial_task() -> usize {
    1 + 1
}

async fn yield_task() -> usize {
    let val = 1 + 1;
    tokio::task::yield_now().await;
    val
}

/// Simulates a callback-style handler with captured state that survives an await.
/// This is the pattern where Box::pin typically gets used in production.
async fn handler_task() -> usize {
    // Simulate captured state (e.g., request context, buffer, etc.)
    let buf = [0u8; 512];
    let val = buf.len();
    tokio::task::yield_now().await;
    val
}

/// Run a benchmark: spawn N tasks, await all. Reuses pre-allocated handles vec.
fn run_bench<F, Fut>(
    rt: &tokio::runtime::Runtime,
    spawn_fn: F,
) -> (f64, u64, u64)
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = usize> + Send + 'static,
{
    // Pre-allocate handles vec during warmup (outside measurement)
    let mut handles: Vec<tokio::task::JoinHandle<usize>> = Vec::with_capacity(NUM_TASKS);

    // Warmup — also primes the cell cache
    for _ in 0..WARMUP_ITERS {
        rt.block_on(async {
            for _ in 0..NUM_TASKS {
                handles.push(tokio::spawn(spawn_fn()));
            }
            for h in handles.drain(..) {
                let _ = h.await;
            }
        });
    }

    let mut total_us = 0.0;
    let mut total_allocs = 0u64;
    let mut total_alloc_bytes = 0u64;

    for _ in 0..BENCH_ITERS {
        reset_counters();
        enable_counting();
        let start = Instant::now();

        rt.block_on(async {
            for _ in 0..NUM_TASKS {
                handles.push(tokio::spawn(spawn_fn()));
            }
            for h in handles.drain(..) {
                let _ = h.await;
            }
        });

        let elapsed = start.elapsed();
        disable_counting();
        let (ac, ab, _, _) = read_counters();

        total_us += elapsed.as_micros() as f64;
        total_allocs += ac;
        total_alloc_bytes += ab;
    }

    (
        total_us / BENCH_ITERS as f64,
        total_allocs / BENCH_ITERS as u64,
        total_alloc_bytes / BENCH_ITERS as u64,
    )
}

/// Benchmark: spawn N trivial tasks on current_thread, await all.
fn bench_spawn_current_thread_trivial() -> (f64, u64, u64) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    run_bench(&rt, trivial_task)
}

/// Benchmark: spawn N yielding tasks on current_thread, await all.
fn bench_spawn_current_thread_yield() -> (f64, u64, u64) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    run_bench(&rt, yield_task)
}

/// Benchmark: spawn N tasks on multi_thread (1 worker), await all.
fn bench_spawn_multi_thread_trivial() -> (f64, u64, u64) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    run_bench(&rt, trivial_task)
}

/// Benchmark: spawn N handler-style tasks (512-byte captured state) on current_thread.
fn bench_spawn_current_thread_handler() -> (f64, u64, u64) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    run_bench(&rt, handler_task)
}

fn main() {
    let (us1, ac1, ab1) = bench_spawn_current_thread_trivial();
    let (us2, ac2, ab2) = bench_spawn_current_thread_yield();
    let (us3, ac3, ab3) = bench_spawn_multi_thread_trivial();
    let (us4, ac4, ab4) = bench_spawn_current_thread_handler();

    // Per-task metrics
    let allocs_per_task_trivial = ac1 as f64 / NUM_TASKS as f64;
    let bytes_per_task_trivial = ab1 as f64 / NUM_TASKS as f64;
    let allocs_per_task_yield = ac2 as f64 / NUM_TASKS as f64;
    let allocs_per_task_mt = ac3 as f64 / NUM_TASKS as f64;
    let allocs_per_task_handler = ac4 as f64 / NUM_TASKS as f64;

    // Total allocs across all benchmarks
    let total_allocs = ac1 + ac2 + ac3 + ac4;
    // Total time across all benchmarks
    let total_us = us1 + us2 + us3 + us4;

    // Output METRIC lines for autoresearch
    println!("METRIC total_allocs={total_allocs}");
    println!("METRIC total_us={total_us:.0}");
    println!("METRIC ct_trivial_us={us1:.0}");
    println!("METRIC ct_trivial_allocs={ac1}");
    println!("METRIC ct_trivial_bytes={ab1}");
    println!("METRIC ct_yield_us={us2:.0}");
    println!("METRIC ct_yield_allocs={ac2}");
    println!("METRIC ct_yield_bytes={ab2}");
    println!("METRIC mt_trivial_us={us3:.0}");
    println!("METRIC mt_trivial_allocs={ac3}");
    println!("METRIC mt_trivial_bytes={ab3}");
    println!("METRIC ct_handler_us={us4:.0}");
    println!("METRIC ct_handler_allocs={ac4}");
    println!("METRIC ct_handler_bytes={ab4}");
    println!("METRIC allocs_per_task_trivial={allocs_per_task_trivial:.2}");
    println!("METRIC bytes_per_task_trivial={bytes_per_task_trivial:.0}");
    println!("METRIC allocs_per_task_yield={allocs_per_task_yield:.2}");
    println!("METRIC allocs_per_task_mt={allocs_per_task_mt:.2}");
    println!("METRIC allocs_per_task_handler={allocs_per_task_handler:.2}");
}
