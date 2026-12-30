//! Work on the files of a tree by several threads, handed over in path order.

use std::collections::HashMap;
use std::io;
use std::sync::{Condvar, Mutex, MutexGuard};

/// Files that may be under way or waiting for their turn at once. It bounds what
/// is in memory while one slow file holds up those after it.
const WINDOW: usize = 128;

struct Turns<T> {
    /// The next file to work on, and the next to take.
    next: usize,
    taken: usize,
    stopped: bool,
    done: HashMap<usize, T>,
}

struct Line<T> {
    turns: Mutex<Turns<T>>,
    ready: Condvar,
    room: Condvar,
}

impl<T> Line<T> {
    fn lock(&self) -> MutexGuard<'_, Turns<T>> {
        self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Stops the line when a thread leaves it early, so that no other waits for a
/// file that will not come.
struct Leave<'a, T> {
    line: &'a Line<T>,
    finished: bool,
}

impl<T> Drop for Leave<'_, T> {
    fn drop(&mut self) {
        if !self.finished {
            self.line.lock().stopped = true;
            self.line.ready.notify_all();
            self.line.room.notify_all();
        }
    }
}

/// Do `work` for each of `count` files on `threads` threads, and `take` what it
/// makes on this one, in order. A thread that is done with a file goes on with the
/// next, so a big file holds up nobody, and it keeps the state that `start` made
/// for it: what it learns about the tree serves all the files that it gets.
pub(super) fn in_order<S, T: Send>(
    count: usize,
    threads: usize,
    start: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> io::Result<T> + Sync,
    mut take: impl FnMut(T) -> io::Result<()>,
) -> io::Result<()> {
    if threads <= 1 {
        let mut state = start();
        return (0..count).try_for_each(|at| take(work(&mut state, at)?));
    }
    let turns = Turns { next: 0, taken: 0, stopped: false, done: HashMap::new() };
    let line = Line { turns: Mutex::new(turns), ready: Condvar::new(), room: Condvar::new() };
    let run = || {
        let mut leave = Leave { line: &line, finished: false };
        let mut state = start();
        loop {
            let mut turns = line.lock();
            while !turns.stopped && turns.next < count && turns.next >= turns.taken + WINDOW {
                turns = line.room.wait(turns).unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            if turns.stopped || turns.next >= count {
                break;
            }
            let at = turns.next;
            turns.next += 1;
            drop(turns);
            let made = work(&mut state, at);
            let mut turns = line.lock();
            turns.done.insert(at, made);
            if turns.taken == at {
                line.ready.notify_one();
            }
        }
        leave.finished = true;
    };
    let mut collect = || {
        let mut leave = Leave { line: &line, finished: false };
        for at in 0..count {
            let mut turns = line.lock();
            let made = loop {
                if let Some(made) = turns.done.remove(&at) {
                    break made;
                }
                if turns.stopped {
                    return Err(io::Error::other("a worker panicked"));
                }
                turns = line.ready.wait(turns).unwrap_or_else(|poisoned| poisoned.into_inner());
            };
            turns.taken = at + 1;
            drop(turns);
            line.room.notify_all();
            take(made?)?;
        }
        leave.finished = true;
        Ok(())
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(scope, run)
                    .expect("cannot start a worker thread")
            })
            .collect();
        let result = collect();
        // One that panicked has been reported above: joined, it does not take
        // this thread with it.
        for worker in workers {
            let _ = worker.join();
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    const FILES: usize = 1000;

    #[test]
    fn files_are_taken_in_order_and_no_more_than_a_window_waits() {
        for threads in [0, 1, 3, 8] {
            let (starts, open, most) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
            let mut taken = Vec::new();
            let start = || starts.fetch_add(1, Ordering::SeqCst);
            let work = |_: &mut usize, at: usize| {
                most.fetch_max(open.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                if at == 5 {
                    std::thread::sleep(Duration::from_millis(30));
                }
                Ok(at)
            };
            in_order(FILES, threads, start, work, |at| {
                open.fetch_sub(1, Ordering::SeqCst);
                taken.push(at);
                Ok(())
            })
            .unwrap();
            assert!(taken.iter().copied().eq(0..FILES), "{threads} threads");
            assert_eq!(starts.into_inner(), threads.max(1), "one state for each thread");
            // One more than the window: a file is out of it just before it is taken.
            let most = most.into_inner();
            assert!(most <= WINDOW + 1, "{most} files at once on {threads} threads");
        }
    }

    #[test]
    fn an_error_ends_the_work_wherever_it_happens() {
        for threads in [1, 8] {
            for failing in [0, 500, FILES - 1] {
                let mut taken = 0;
                let work = |_: &mut (), at: usize| if at == failing { Err(io::Error::other("no file")) } else { Ok(at) };
                let result = in_order(FILES, threads, || (), work, |_| {
                    taken += 1;
                    Ok(())
                });
                assert_eq!(result.unwrap_err().to_string(), "no file");
                assert_eq!(taken, failing, "all before it are taken");
                let take = |at: usize| if at == failing { Err(io::Error::other("disk full")) } else { Ok(()) };
                let result = in_order(FILES, threads, || (), |_, at| Ok(at), take);
                assert_eq!(result.unwrap_err().to_string(), "disk full");
            }
        }
    }

    #[test]
    fn a_worker_that_panics_is_an_error_and_not_a_wait_without_end() {
        let work = |_: &mut (), at: usize| if at == 300 { panic!("expected by this test") } else { Ok(at) };
        let result = in_order(FILES, 4, || (), work, |_| Ok(()));
        assert_eq!(result.unwrap_err().to_string(), "a worker panicked");
    }

    #[test]
    fn no_files_are_no_work() {
        in_order(0, 4, || (), |_, _| Ok(()), |()| panic!("there is nothing to take")).unwrap();
    }
}
