//! What all searches with random nights share. `scripts/random-nights.sh` starts them. It sets the variables: the kind
//! of night (or `all`) with the first number and the one after the last, an older command to compare with, and a
//! folder to keep the photos in. Without a kind, a search lists them.

use std::env;
use std::fs::{self, File};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Instant;

use made_up_sequences::Random;

use crate::command;

/// A night that is drawn at random but is the same in every run.
pub trait Night: Sized + 'static {
    const KINDS: &'static [Kind<Self>];
    type Judged: Judged;

    /// The same number always gives the same night.
    fn draw(kind: &Kind<Self>, number: u32) -> Self;

    /// Everything that makes it different from a clear night, in one line.
    fn describe(&self) -> String;

    /// Writes its photos.
    fn write(&self, folder: &Path);

    /// Stacks its photos with a `star-line` command and compares the result with what is really there. If the command
    /// fails, this returns why.
    fn judge(&self, photos: &Path, star_line: &Path) -> Result<Self::Judged, String>;
}

/// What a command made of a night.
pub trait Judged: Send + Sized {
    /// What is wrong, one thing in each line.
    fn wrong(&self) -> &[String];

    /// What an older command did better, if there is anything.
    fn worse_than(&self, before: &Self) -> Option<String>;

    /// What else is worth a line if anything is wrong.
    fn also(&self) -> Option<String> {
        None
    }

    fn sum_up(all: &[&Self]) -> String;
}

/// A kind of night, such as those with a changed clock.
pub struct Kind<N> {
    pub name: &'static str,
    /// What happens in its nights, for those who choose one.
    pub what: &'static str,
    pub tested: Tested,
    /// Makes a clear night one of this kind.
    pub change: fn(&mut N, &mut Random),
}

/// Whether `cargo test` checks a night of a kind. `scripts/random-nights.sh` can check them all.
pub enum Tested {
    Always,
    /// It doesn't, and this is why.
    OnlyInSearches(&'static str),
}

impl<N> Kind<N> {
    /// Where the random numbers for a night begin. The kind counts too, or the first night of every kind would have the
    /// same sky.
    pub fn random(&self, number: u32) -> Random {
        Random::new(self.name.bytes().fold(number, |seed, letter| {
            seed.wrapping_mul(31).wrapping_add(u32::from(letter))
        }))
    }
}

/// Stacks photos on the processor. Returns how many seconds that took, or why it failed.
pub fn stack(star_line: &Path, more: &[&str], photos: &Path, out: &Path) -> Result<f64, String> {
    let started = Instant::now();
    let output = Command::new(star_line)
        .args(["stack", "--on", "processor"])
        .args(more)
        .arg(photos)
        .arg("--out")
        .arg(out)
        .env("RAYON_NUM_THREADS", "2") // because many of them run at once
        .output()
        .map_err(|error| format!("the command doesn't start: {error}"))?;
    let seconds = started.elapsed().as_secs_f64();
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!("the command failed: {said}"));
    }
    if !out.join("stack.tif").exists() || !out.join("report.json").exists() {
        return Err("the command wrote no picture or no report".to_owned());
    }
    Ok(seconds)
}

/// Checks that nothing is wrong in one night of each kind that is always tested.
#[track_caller]
pub fn assert_nothing_is_wrong<N: Night>() -> Vec<N::Judged> {
    const NUMBER: u32 = 0;
    let kinds = N::KINDS.iter();
    let kinds: Vec<_> = kinds
        .filter(|kind| matches!(kind.tested, Tested::Always))
        .collect();
    let all = Mutex::new(Vec::new());
    for_each(0..kinds.len() as u32, |place| {
        let kind = kinds[place as usize];
        let judged = judge::<N>(kind, NUMBER);
        let (wrong, name) = (judged.wrong(), kind.name);
        let what = || N::draw(kind, NUMBER).describe();
        assert!(wrong.is_empty(), "{name} {NUMBER}: {wrong:?}\n{}", what());
        all.lock().unwrap().push(judged);
    });
    all.into_inner().unwrap()
}

/// Draws one night, and stacks and judges it.
#[track_caller]
pub fn judge<N: Night>(kind: &Kind<N>, number: u32) -> N::Judged {
    let night = N::draw(kind, number);
    let photos = tempfile::tempdir().unwrap();
    night.write(photos.path());
    let judged = night.judge(photos.path(), &command::path());
    let (name, what) = (kind.name, night.describe());
    judged.unwrap_or_else(|why| panic!("{name} {number}: {why}\n{what}"))
}

/// Does some work for each number, several at once: as many as `cargo test` runs tests at once.
fn for_each(numbers: Range<u32>, work: impl Fn(u32) + Sync) {
    let asked = env::var("RUST_TEST_THREADS").ok();
    let asked = asked.and_then(|threads| threads.parse().ok());
    let at_once = asked.unwrap_or_else(|| thread::available_parallelism().map_or(1, usize::from));
    let next = AtomicU32::new(numbers.start);
    thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| {
                loop {
                    let number = next.fetch_add(1, Ordering::Relaxed);
                    if number >= numbers.end {
                        return;
                    }
                    work(number);
                }
            });
        }
    });
}

/// Draws, stacks and judges the nights that were asked for. Fails if one is worse than with the older command, or if one
/// of the commands failed, because nobody knows then.
pub fn search<N: Night>() {
    let asked = env::var("RANDOM_NIGHTS").expect("scripts/random-nights.sh sets this");
    let against = env::var_os("RANDOM_NIGHTS_AGAINST").map(PathBuf::from);
    let kept = env::var_os("RANDOM_NIGHTS_KEPT").map(PathBuf::from);
    let asked: Vec<_> = asked.split_whitespace().collect();
    let [name, first, end] = asked[..] else {
        list(N::KINDS);
        return;
    };
    let numbers = first.parse().unwrap()..end.parse().unwrap();
    let kinds = N::KINDS.iter();
    let kinds: Vec<_> = kinds
        .filter(|kind| name == "all" || name == kind.name)
        .collect();
    assert!(!kinds.is_empty(), "there is no kind of night called {name}");
    assert!(!numbers.is_empty(), "there is no night to draw");

    // Two searches at once would slow each other down, also from two copies of the repo.
    let lock = File::create(env::temp_dir().join("star-line-random-nights.lock")).unwrap();
    if lock.try_lock().is_err() {
        println!("Waiting until another search has finished");
        lock.lock().unwrap();
    }
    let now = command::path();
    let compared = compare(&kinds, numbers, &now, against.as_deref(), kept.as_deref());
    for Kind { name, .. } in kinds {
        let of_kind = || compared.iter().filter(|night| night.kind == *name);
        let now = of_kind().filter_map(|night| night.now.as_ref().ok());
        let now: Vec<_> = now.collect();
        println!("{name}: {}", N::Judged::sum_up(&now));
        if against.is_some() {
            let before = of_kind().filter_map(|night| night.before.as_ref());
            let before: Vec<_> = before.filter_map(|judged| judged.as_ref().ok()).collect();
            println!("{name} before: {}", N::Judged::sum_up(&before));
        }
    }
    if let Err(why) = is_good_enough(&compared) {
        panic!("{why}");
    }
}

/// Draws nights, has one or two commands stack them, and says what is wrong as soon as it knows.
fn compare<N: Night>(
    kinds: &[&Kind<N>],
    numbers: Range<u32>,
    now: &Path,
    before: Option<&Path>,
    kept: Option<&Path>,
) -> Vec<Compared<N::Judged>> {
    let nights: Vec<_> = kinds
        .iter()
        .flat_map(|kind| numbers.clone().map(move |number| (*kind, number)))
        .collect();
    let compared = Mutex::new(Vec::new());
    for_each(0..nights.len() as u32, |place| {
        let (kind, number) = nights[place as usize];
        let night = N::draw(kind, number);
        let temporary = tempfile::tempdir().unwrap();
        let photos = match kept {
            Some(kept) => kept.join(format!("{}-{number}", kind.name)),
            None => temporary.path().to_owned(),
        };
        fs::create_dir_all(&photos).unwrap();
        night.write(&photos);
        let night_compared = Compared {
            kind: kind.name,
            now: night.judge(&photos, now),
            before: before.map(|before| night.judge(&photos, before)),
        };
        let mut compared = compared.lock().unwrap();
        let lines = night_compared.lines();
        if !lines.is_empty() {
            println!("{} {number}: {}", kind.name, night.describe());
            lines.iter().for_each(|line| println!("    {line}"));
        }
        compared.push(night_compared);
    });
    compared.into_inner().unwrap()
}

/// If a command failed, nobody knows whether the night is worse.
fn is_good_enough<J: Judged>(compared: &[Compared<J>]) -> Result<(), String> {
    let failed = compared.iter().filter(|night| night.failed()).count();
    let worse = compared.iter().filter(|night| night.worse().is_some());
    match (worse.count(), failed) {
        (0, 0) => Ok(()),
        (worse, failed) => Err(format!(
            "{worse} nights are worse than before, and in {failed} a command failed"
        )),
    }
}

fn list<N>(kinds: &[Kind<N>]) {
    for Kind {
        name, what, tested, ..
    } in kinds
    {
        let why = match tested {
            Tested::Always => String::new(),
            Tested::OnlyInSearches(why) => format!(" ({why})"),
        };
        println!("{name:18} {what}{why}");
    }
}

/// What a new command made of a night, and an older one, if there is one.
struct Compared<J> {
    kind: &'static str,
    now: Result<J, String>,
    before: Option<Result<J, String>>,
}

impl<J: Judged> Compared<J> {
    fn failed(&self) -> bool {
        self.now.is_err() || matches!(self.before, Some(Err(_)))
    }

    fn worse(&self) -> Option<String> {
        match (&self.now, &self.before) {
            (Ok(now), Some(Ok(before))) => now.worse_than(before),
            _ => None,
        }
    }

    /// Everything that is wrong. There is nothing to say about most nights.
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (version, judged) in [("now", Some(&self.now)), ("before", self.before.as_ref())] {
            const SHOWN: usize = 4;
            let wrong = match judged {
                Some(Ok(judged)) => judged.wrong(),
                Some(Err(why)) => std::slice::from_ref(why),
                None => &[],
            };
            for wrong in wrong.iter().take(SHOWN) {
                lines.push(format!("{version}: {wrong}"));
            }
            if wrong.len() > SHOWN {
                lines.push(format!("{version}: and {} more", wrong.len() - SHOWN));
            }
        }
        lines.extend(self.worse().map(|what| format!("WORSE: {what}")));
        if !lines.is_empty() {
            let also = self.now.as_ref().ok().and_then(Judged::also);
            lines.splice(0..0, also);
        }
        lines
    }
}

/// A night for the search's own test. The names of the commands say how many faults they leave in it.
struct Pretended;

impl Night for Pretended {
    const KINDS: &'static [Kind<Self>] = &[Kind {
        name: "pretended",
        what: "",
        tested: Tested::Always,
        change: |_, _| {},
    }];
    type Judged = Vec<String>;

    fn draw(_: &Kind<Self>, _: u32) -> Self {
        Self
    }

    fn describe(&self) -> String {
        String::new()
    }

    fn write(&self, folder: &Path) {
        fs::write(folder.join("photo"), "").unwrap();
    }

    fn judge(&self, photos: &Path, star_line: &Path) -> Result<Vec<String>, String> {
        assert!(photos.join("photo").exists());
        let faults = star_line.to_str().unwrap().parse();
        let faults: usize = faults.map_err(|_| "the command failed".to_owned())?;
        Ok(vec!["fault".to_owned(); faults])
    }
}

impl Judged for Vec<String> {
    fn wrong(&self) -> &[String] {
        self
    }

    fn worse_than(&self, before: &Self) -> Option<String> {
        (self.len() > before.len()).then(|| "more faults".to_owned())
    }

    fn sum_up(_: &[&Self]) -> String {
        String::new()
    }
}

#[test]
fn a_search_fails_if_a_night_is_worse_or_a_command_fails() {
    let kinds: Vec<_> = Pretended::KINDS.iter().collect();
    let result = |now: &str, before: Option<&str>| {
        let compared = compare(&kinds, 0..3, now.as_ref(), before.map(Path::new), None);
        assert_eq!(compared.len(), 3);
        is_good_enough(&compared)
    };
    assert_eq!(result("1", Some("1")), Ok(()));
    assert_eq!(result("1", Some("2")), Ok(()), "better");
    assert_eq!(result("1", None), Ok(()), "nothing to compare with");
    let why = "3 nights are worse than before, and in 0 a command failed";
    assert_eq!(result("2", Some("1")), Err(why.to_owned()));
    let why = "0 nights are worse than before, and in 3 a command failed";
    assert_eq!(result("broken", Some("1")), Err(why.to_owned()));
    assert_eq!(result("1", Some("broken")), Err(why.to_owned()));
    assert_eq!(result("broken", None), Err(why.to_owned()));
}
