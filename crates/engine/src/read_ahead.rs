//! Reads the photos of a sequence ahead of time. Reading is the slowest part of a stack and one photo
//! can't be read by several threads, so several photos are read at once. What has to be measured in each of them
//! is measured at the same time, because that is work for the processor too.

use std::collections::VecDeque;
use std::iter;
use std::path::PathBuf;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Instant;

use crate::Error;
use crate::photo::{Frame, Reader};

/// The most memory that frames may take while they are read or wait for their turn. It leaves enough for
/// everything else on a computer with 16 GB.
const MOST_MEMORY: usize = 3 << 30;

/// A photo that has been read, or the reason why it can't be.
pub(crate) struct Reading<M> {
    /// What was measured in it.
    pub measured: Result<M, Error>,
    /// How long reading it took.
    pub seconds: f64,
    /// How long measuring it took.
    pub measuring_seconds: f64,
}

/// Reads photos on several threads, measures each there, and hands what that gives to `stack` in the order of
/// `files`. `measure` gets the number of the photo too, and can hand on the frame. However many photos there are,
/// only a few are in memory at any time.
pub(crate) fn read_ahead<M: Send, T>(
    reader: &Reader,
    files: &[&PathBuf],
    measure: impl Fn(usize, Frame) -> M + Sync,
    stack: impl FnOnce(&mut dyn Iterator<Item = Reading<M>>) -> T,
) -> T {
    let fit = MOST_MEMORY / reader.memory_for_one().max(1);
    let at_once = rayon::current_num_threads().min(fit).max(1);

    let (jobs, open_jobs) = mpsc::channel::<(usize, mpsc::SyncSender<Reading<M>>)>();
    let open_jobs = Mutex::new(open_jobs);
    let next_job = || {
        let jobs = open_jobs.lock().expect("no thread panics while it waits");
        jobs.recv()
    };
    let work = || {
        while let Ok((number, answer)) = next_job() {
            let started = Instant::now();
            let frame = reader.read(files[number]);
            let seconds = started.elapsed().as_secs_f64();
            let measured = frame.map(|frame| measure(number, frame));
            let measuring_seconds = started.elapsed().as_secs_f64() - seconds;
            // Nobody listens any more if the stack has stopped because of an earlier photo.
            let reading = Reading {
                measured,
                seconds,
                measuring_seconds,
            };
            answer.send(reading).ok();
        }
    };
    thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(work);
        }
        let mut numbers = 0..files.len();
        let mut ahead = VecDeque::new();
        // Once this iterator is gone there are no more jobs, and the threads end.
        let mut frames = iter::from_fn(move || {
            // One more than there are threads, because the first is handed over.
            for number in numbers.by_ref().take(at_once + 1 - ahead.len()) {
                let (answer, reading) = mpsc::sync_channel(1);
                jobs.send((number, answer))
                    .expect("the threads wait for jobs");
                ahead.push_back(reading);
            }
            let first = ahead.pop_front()?;
            Some(first.recv().expect("every job is answered"))
        });
        stack(&mut frames)
    })
}
