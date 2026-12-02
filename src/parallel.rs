//! Work on several threads with results in the order of the items, the same on any thread count, and the meter of
//! that schedule.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Thread count: from settings, or half of the cores. Threads share cache and memory bandwidth: more than half
/// of the cores does not speed up the search, it only burns CPU.
pub(crate) fn thread_count(configured: usize) -> usize {
    if configured > 0 {
        return configured;
    }
    let cores = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(2);
    (cores / 2).max(1)
}

/// `work` on every item on as many threads, the results in the order of the items: the same on any thread count.
/// With `GENETIC_STATS` every call is a batch of the meter of the schedule (`schedule`).
pub(crate) fn map_in_parallel<T: Sync, R: Send>(items: &[T], threads: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let batch = schedule::begin(threads);
    let work = |slot: usize, item: &T| match &batch {
        Some(batch) => batch.time(slot, || work(item)),
        None => work(item),
    };
    let results = if threads <= 1 || items.len() <= 1 {
        items.iter().map(|item| work(0, item)).collect()
    } else {
        let next = AtomicUsize::new(0);
        let results: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
        let (next_ref, results_ref, work_ref) = (&next, &results, &work);
        std::thread::scope(|scope| {
            for slot in 0..threads.min(items.len()) {
                scope.spawn(move || {
                    loop {
                        let index = next_ref.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else { break };
                        let result = work_ref(slot, item);
                        *results_ref[index].lock().expect("result is not poisoned") = Some(result);
                    }
                });
            }
        });
        results.into_iter().map(|result| result.into_inner().expect("result is not poisoned").expect("every item is done")).collect()
    };
    if let Some(batch) = batch {
        batch.end(items.len());
    }
    results
}

/// With `GENETIC_STATS`: the meter of the schedule. Every call of `map_in_parallel` is a batch of the phase of the search
/// that is under way (`phase`): its wall time, the tasks each thread ran — wall and thread CPU —, the thread-time idle
/// inside it, and the serial work on the calling thread since the batch before. No change of the search.
pub mod schedule {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::time::Instant;

    /// The lower bounds of the sizes of batches counted apart: 1, 2–3, 4–7, 8–15, 16–63, 64–255, 256 and more.
    pub const SIZE_BOUNDS: [usize; 7] = [1, 2, 4, 8, 16, 64, 256];

    /// One phase of the search: its batches and the serial work before them, in seconds.
    #[derive(Debug, Clone, Default, serde::Serialize)]
    pub struct PhaseTally {
        pub batches: usize,
        pub tasks: usize,
        /// Wall time inside its batches, and on the calling thread before them since the batch before.
        pub batch_seconds: f64,
        pub serial_seconds: f64,
        /// Thread-seconds running tasks, by the wall clock and by the threads' CPU.
        pub busy_seconds: f64,
        pub cpu_seconds: f64,
        /// Thread-seconds idle inside batches: threads the batch had no task for; threads before their first task;
        /// threads done before the batch ended.
        pub idle_unused: f64,
        pub idle_start: f64,
        pub idle_tail: f64,
        /// The slowest task of every batch, summed.
        pub slowest_seconds: f64,
        /// The least wall time of every batch on its threads in any order of its tasks, summed: its slowest task, or
        /// its busy time over its threads when that is longer.
        pub floor_seconds: f64,
        /// Batches by size, from `SIZE_BOUNDS`.
        pub sizes: [usize; SIZE_BOUNDS.len()],
        /// The threads of a batch: the capacity is this many times the wall time.
        pub threads: usize,
    }

    struct State {
        phase: &'static str,
        last_end: Option<Instant>,
        phases: BTreeMap<&'static str, PhaseTally>,
    }

    static STATE: Mutex<State> = Mutex::new(State { phase: "other", last_end: None, phases: BTreeMap::new() });

    fn state() -> std::sync::MutexGuard<'static, State> {
        STATE.lock().expect("the schedule is not poisoned")
    }

    /// A search starts: the meter empties and its clock starts in the phase `initial`.
    pub fn start() {
        if crate::stats::enabled() {
            let mut state = state();
            state.phases.clear();
            state.phase = "initial";
            state.last_end = Some(Instant::now());
        }
    }

    /// The phase the next batches and the serial work before them belong to.
    pub fn phase(name: &'static str) {
        if crate::stats::enabled() {
            state().phase = name;
        }
    }

    /// The search ends: the serial work since the last batch goes to the phase under way, and the clock stops.
    pub fn finish() {
        let mut state = state();
        if let Some(last) = state.last_end.take() {
            let phase = state.phase;
            state.phases.entry(phase).or_default().serial_seconds += last.elapsed().as_secs_f64();
        }
    }

    /// The phases of the search that ended, emptied.
    pub fn take() -> BTreeMap<&'static str, PhaseTally> {
        std::mem::take(&mut state().phases)
    }

    /// A batch under way: its start and every task — thread slot, start, end, thread CPU.
    pub struct Batch {
        started: Instant,
        threads: usize,
        tasks: Mutex<Vec<(usize, f64, f64, f64)>>,
    }

    /// A batch begins on `threads` threads; the serial work since the batch before is counted. None without the meter.
    pub fn begin(threads: usize) -> Option<Batch> {
        if !crate::stats::enabled() {
            return None;
        }
        let started = Instant::now();
        let mut state = state();
        if let Some(last) = state.last_end {
            let phase = state.phase;
            state.phases.entry(phase).or_default().serial_seconds += started.duration_since(last).as_secs_f64();
        }
        Some(Batch { started, threads: threads.max(1), tasks: Mutex::new(Vec::new()) })
    }

    impl Batch {
        /// One task on a thread slot, timed.
        pub fn time<R>(&self, slot: usize, task: impl FnOnce() -> R) -> R {
            let (start, cpu) = (self.started.elapsed().as_secs_f64(), cpu_time::ThreadTime::now());
            let result = task();
            let (end, cpu) = (self.started.elapsed().as_secs_f64(), cpu.elapsed().as_secs_f64());
            self.tasks.lock().expect("the tasks are not poisoned").push((slot, start, end, cpu));
            result
        }

        /// The batch of `size` tasks ended: its tally goes to the phase under way.
        pub fn end(self, size: usize) {
            let wall = self.started.elapsed().as_secs_f64();
            let tasks = self.tasks.into_inner().expect("the tasks are not poisoned");
            let mut slots: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
            for &(slot, start, end, _) in &tasks {
                let span = slots.entry(slot).or_insert((start, end));
                span.0 = span.0.min(start);
                span.1 = span.1.max(end);
            }
            let mut state = state();
            state.last_end = Some(Instant::now());
            let phase = state.phase;
            let tally = state.phases.entry(phase).or_default();
            tally.batches += 1;
            tally.tasks += size;
            tally.threads = tally.threads.max(self.threads);
            tally.batch_seconds += wall;
            tally.busy_seconds += tasks.iter().map(|(_, start, end, _)| end - start).sum::<f64>();
            tally.cpu_seconds += tasks.iter().map(|(_, _, _, cpu)| cpu).sum::<f64>();
            tally.idle_unused += self.threads.saturating_sub(slots.len()) as f64 * wall;
            tally.idle_start += slots.values().map(|(first, _)| first).sum::<f64>();
            tally.idle_tail += slots.values().map(|(_, last)| wall - last).sum::<f64>();
            let slowest = tasks.iter().map(|(_, start, end, _)| end - start).fold(0.0, f64::max);
            let busy: f64 = tasks.iter().map(|(_, start, end, _)| end - start).sum();
            tally.slowest_seconds += slowest;
            tally.floor_seconds += slowest.max(busy / self.threads.min(size.max(1)) as f64);
            let bucket = SIZE_BOUNDS.iter().rposition(|&bound| size >= bound).unwrap_or(0);
            tally.sizes[bucket] += 1;
        }
    }
}
