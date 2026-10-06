//! Parallel candidate evaluation. Threads take tasks one by one from a shared counter and store each result
//! in the task's slot: result order does not depend on the thread count, so neither does the search.

use crate::evaluation::{EvaluationContext, EvaluationSummary, evaluate_within};
use crate::genes::Genes;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Task: genes, the parent summary whose routes may be reused, and a score bound — a candidate known to be
/// worse than the bound is cut off before labels.
pub struct EvaluationTask {
    pub genes: Genes,
    pub parent: Option<Arc<EvaluationSummary>>,
    pub limit: f64,
}

fn run(context: &EvaluationContext, task: &EvaluationTask) -> Option<EvaluationSummary> {
    evaluate_within(context, &task.genes, task.parent.as_deref(), task.limit)
        .map(|evaluation| evaluation.summary())
}

/// Thread count: from settings, or half of the cores. Threads share cache and memory bandwidth: more than half
/// of the cores does not speed up the search, it only burns CPU.
pub fn thread_count(configured: usize) -> usize {
    if configured > 0 {
        return configured;
    }
    let cores = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(2);
    (cores / 2).max(1)
}

/// Evaluates the tasks; result i is the evaluation of task i, None means the task was cut off by the bound.
pub fn evaluate_in_parallel(
    context: &EvaluationContext,
    tasks: &[EvaluationTask],
    threads: usize,
) -> Vec<Option<EvaluationSummary>> {
    if threads <= 1 || tasks.len() <= 1 {
        return tasks.iter().map(|task| run(context, task)).collect();
    }
    let next_task = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Option<EvaluationSummary>>>> =
        tasks.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..threads.min(tasks.len()) {
            scope.spawn(|| {
                loop {
                    let index = next_task.fetch_add(1, Ordering::Relaxed);
                    let Some(task) = tasks.get(index) else { break };
                    let summary = run(context, task);
                    *results[index].lock().expect("result is not poisoned") = Some(summary);
                }
            });
        }
    });
    results
        .into_iter()
        .map(|result| {
            result
                .into_inner()
                .expect("result is not poisoned")
                .expect("task is evaluated")
        })
        .collect()
}
