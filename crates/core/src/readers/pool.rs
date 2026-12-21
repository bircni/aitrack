use crate::Locked;
use std::sync::Mutex;

/// A thread per this much work: below it, starting one costs more than it saves.
const BYTES_PER_WORKER: u64 = 24 * 1024 * 1024;
/// More hold more transcripts in memory at once for little speed.
const MAX_WORKERS: usize = 4;

/// Runs `work` over `items`, `bytes` of transcripts in all, with up to four threads. Results are in input order.
pub fn map_all<I: Send, T: Send>(items: Vec<I>, bytes: u64, work: impl Fn(I) -> T + Sync) -> Vec<T> {
    let parallelism = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let by_bytes = usize::try_from(bytes / BYTES_PER_WORKER).unwrap_or(usize::MAX);
    let workers = parallelism.min(MAX_WORKERS).min(items.len()).min(by_bytes);
    if workers < 2 {
        return items.into_iter().map(work).collect();
    }
    let results = Mutex::new(Vec::with_capacity(items.len()));
    let queue = Mutex::new(items.into_iter().enumerate());
    std::thread::scope(|threads| {
        for _ in 0..workers {
            threads.spawn(|| {
                loop {
                    let next = queue.locked().next();
                    let Some((index, item)) = next else { break };
                    let result = work(item);
                    results.locked().push((index, result));
                }
            });
        }
    });
    // A worker that panics takes the scope down with it, so every index is here.
    let mut results = results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_input_order_with_or_without_threads() {
        for bytes in [0, u64::MAX] {
            let got = map_all((0..40).collect(), bytes, |i: u32| i * 2);
            assert_eq!(got, (0..40).map(|i| i * 2).collect::<Vec<_>>());
        }
    }
}
