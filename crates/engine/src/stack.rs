use std::path::PathBuf;
use std::time::Instant;

use serde::Serialize;

use crate::balance::{self, Balance, ForegroundShare, Look, Share};
use crate::camera::{self, CameraTurns};
use crate::closest_sky::ClosestSky;
use crate::coarse::Coarse;
use crate::graphics_card::GraphicsCard;
use crate::names::file_name;
use crate::photo::{Frame, Reader};
use crate::picture::turned_size;
use crate::processor::Processor;
use crate::read_ahead::{Reading, read_ahead};
use crate::report::StepSeconds;
use crate::sequence::Sequence;
use crate::short_gaps::{Gap, ShortGaps};
use crate::skyline::{Evidence, Glimpse};
use crate::stars::{self, Star, StarPlaces};
use crate::straighten::Shifts;
use crate::{Error, Picture, Project, Report, Skyline, exposure, finish, glow, photo, sky_model};

/// What does the work. The picture is the same either way, give or take the last digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hardware {
    GraphicsCard,
    Processor,
}

/// Develops the frames of a sequence and stacks them. Each kind of hardware has its own, and all of them
/// have to give the same picture. [`Share`] and [`ForegroundShare`] say how much of a frame goes into it.
pub(crate) trait Stacker {
    /// Turns a frame into light, for the next step. If the camera had moved, `shifts` say how to turn the frame back.
    fn develop(&mut self, frame: &Frame, shifts: Option<&Shifts>) -> Result<(), Trouble>;

    /// Adds a share of the frame developed last to the night sky.
    fn add_to_night(&mut self, share: &Share) -> Result<(), Trouble>;

    /// Adds a share of the frame developed last to the average for the foreground. The night sky is there already.
    fn add_to_foreground(&mut self, share: &ForegroundShare) -> Result<(), Trouble>;

    /// Keeps whichever is brighter at each point: the trails so far or a share of the frame developed last, from
    /// which the night sky is taken away if there is one. The choice is made by brightness and takes all three
    /// colours together, because choosing per colour tints faint trails. Of two that are as bright as each other,
    /// the earlier one is kept.
    ///
    /// `stars` says where the frame's stars are, if only those count somewhere.
    fn keep_brightest(&mut self, share: &Share, stars: Option<&StarPlaces>) -> Result<(), Trouble>;

    /// Keeps what was compared last until the next gap is closed.
    fn remember(&mut self) -> Result<(), Trouble>;

    /// Closes the gap between the frame that was remembered and the one that was compared last: at each point, the light
    /// that both show in the gap is kept if it is brighter than the trails there.
    fn close_gap(&mut self, gap: &Gap) -> Result<(), Trouble>;

    /// What was made, not turned upright yet.
    fn finish(self: Box<Self>) -> Result<Layers, Trouble>;
}

/// The parts of a stack.
pub(crate) struct Layers {
    /// `None` in a plain stack.
    pub night: Option<Picture>,
    /// The average for the foreground, if any frame was added to it.
    pub foreground: Option<Picture>,
    pub trails: Picture,
    /// Every second point of the trails, to the right and down, without the light of closed gaps. The noise is measured
    /// there: closed gaps would be mistaken for it where many trails run side by side.
    pub noise: Picture,
}

/// Why a graphics card can't go on.
#[derive(Debug)]
pub(crate) struct Trouble(pub String);

/// How far a stack is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub step: Step,
    /// The frames that this step is done with.
    pub frames_done: usize,
    /// All frames that it is for.
    pub frames: usize,
}

/// What is being done with every frame, one step after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Looking at it: where its stars are, and how bright its sky is.
    Looking,
    /// Adding it to the stack.
    Stacking,
}

/// Makes the stack of a project's photos: the brightest starlight at each point, over the night sky, joined to a clean
/// foreground.
///
/// `on` says what has to do the work. If it is `None`, the graphics card does it if there is one, and the
/// processor if there isn't or if the card can't finish.
///
/// `progress` is told how far the stack is: at the start of every step, and again after every frame. The last step
/// starts over if the processor has to take over from the graphics card.
pub fn stack(
    project: &Project,
    on: Option<Hardware>,
    mut progress: impl FnMut(Progress),
) -> Result<(Picture, Report), Error> {
    let started = Instant::now();
    let mut seconds = StepSeconds::default();
    let folder = photo::find(&project.photos)?;
    let sequence = Sequence::find(&folder.photos, project)?;
    let reader = Reader::new(&sequence.frames, folder.raw)?;
    let card = match on {
        Some(Hardware::Processor) => Ok(None),
        Some(Hardware::GraphicsCard) => GraphicsCard::start(true),
        None => GraphicsCard::start(false),
    };
    seconds.getting_ready = started.elapsed().as_secs_f64();

    let frames_used = names(&sequence.frames);
    let (mut looks, size) = look(&sequence.frames, &reader, &mut seconds, &mut progress)?;
    let find_sky_model = |stars: &[&[Star]]| {
        let size = [size.0, size.1].map(|side| side as f64);
        sky_model::find(&frames_used, stars, &sequence.moments, size)
    };
    let model = measure(&mut seconds.following_the_stars, || {
        let stars: Vec<_> = looks.iter().map(Look::stars).collect();
        find_sky_model(&stars)
    });
    let (model, camera_turns) = measure(&mut seconds.following_the_camera, || {
        let straightens = !project.plain || project.straighten;
        let Some(model) = model.as_ref().ok().filter(|_| straightens) else {
            return (model, None);
        };
        let stars: Vec<_> = looks.iter().map(Look::stars).collect();
        let make = |stars: &[&[Star]]| find_sky_model(stars).ok();
        let (model, turns) = camera::follow(model.clone(), &stars, make, |model, before| {
            CameraTurns::find(&frames_used, &looks, model, before, size, reader.turn())
        });
        if let Some(turns) = &turns {
            for (frame, look) in looks.iter_mut().enumerate() {
                if let Some(look) = look {
                    look.move_stars(|place| turns.straightened(frame, place));
                }
            }
        }
        (Ok(model), turns)
    });
    let (mut sky_model, no_sky_model_because, exposures) =
        measure(&mut seconds.following_the_stars, || {
            let stars: Vec<_> = looks.iter().map(Look::stars).collect();
            let exposures = exposure::find(
                &frames_used,
                &sequence.settings,
                &stars,
                model.as_ref().ok(),
            );
            match model {
                Ok(model) => (Some(model), None, exposures),
                Err(reason) => (None, Some(reason), exposures),
            }
        });
    // A picture that is too small for a sky has no glow to take away.
    let looks = looks.into_iter().collect::<Option<Vec<_>>>();
    let looks = looks.filter(|_| !project.plain);
    let model = sky_model.as_ref();
    let balance = looks.map(|looks| Balance::new(looks, &exposures, model, size, reader.turn()));

    let gaps = model.filter(|_| balance.is_some()).map(|model| {
        let seconds = exposures.own_seconds();
        ShortGaps::find(model, &sequence.usual_steps, &seconds, size, reader.turn())
    });
    let night_sky_from = balance.as_ref().map(|balance| {
        let frames = &balance.night_frames;
        [frames[0], frames[frames.len() - 1]].map(|frame| frames_used[frame].clone())
    });

    let known = Known {
        balance: balance.as_ref(),
        gaps: gaps.as_ref(),
        camera_turns: camera_turns.as_ref().filter(|turns| turns.is_any_moved()),
    };
    let mut graphics_card = None;
    let mut run = |stacker, seconds: &mut StepSeconds| {
        run(
            stacker,
            &sequence.frames,
            &reader,
            known,
            seconds,
            &mut progress,
        )
    };
    let on_card = match card {
        Ok(None) => None,
        Ok(Some(card)) => {
            graphics_card = Some(card.name().to_owned());
            Some(run(Box::new(card), &mut seconds)?)
        }
        Err(trouble) => Some(Err(trouble)),
    };
    let ((mut picture, mut skyline), trouble) = match on_card {
        Some(Ok(done)) => (done, None),
        on_card => {
            let trouble = on_card.and_then(Result::err).map(|Trouble(reason)| reason);
            if on == Some(Hardware::GraphicsCard) {
                let reason = trouble.unwrap_or_else(|| "none was found".to_owned());
                return Err(Error::GraphicsCard { reason });
            }
            graphics_card = None;
            let done = run(Box::<Processor>::default(), &mut seconds)?;
            (done.expect("the processor has no trouble"), trouble)
        }
    };
    let camera_movement = camera_turns.map(|turns| turns.report(&frames_used));
    let cropped_to = (camera_movement.as_ref()).and_then(|movement| movement.cropped_to);
    if let Some(part) = cropped_to {
        picture = measure(&mut seconds.finishing, || picture.part(part));
        sky_model.iter_mut().for_each(|model| model.crop(part));
        skyline.iter_mut().for_each(|skyline| skyline.crop(part));
    }
    let report = Report {
        version: Report::VERSION,
        frames_used,
        order: sequence.order,
        breaks: sequence.breaks,
        clock_changes: sequence.clock_changes,
        frames_left_out: sequence.left_out,
        frames_brought_back: sequence.brought_back,
        time_line: sequence.time_line,
        photos_are_raw: folder.raw,
        files_ignored: names(&folder.others),
        cameras: reader.cameras().to_vec(),
        white_balance: reader.white_balance(),
        settings_changes: exposures.changes,
        night_sky_from,
        sky_model,
        no_sky_model_because,
        camera_movement,
        skyline,
        graphics_card,
        graphics_card_trouble: trouble,
        stacking_seconds: started.elapsed().as_secs_f64(),
        step_seconds: seconds,
    };
    Ok((picture, report))
}

/// What the photos show, and the size of the upright picture. A look is `None` if they are too small to show a sky.
type Looks = (Vec<Option<Look>>, (usize, usize));

/// Looks at all photos once, to know what they show before any of them is stacked.
fn look(
    files: &[PathBuf],
    reader: &Reader,
    seconds: &mut StepSeconds,
    progress: &mut impl FnMut(Progress),
) -> Result<Looks, Error> {
    let measured = |_, frame: Frame| (frame.size(), Look::at(&frame, reader.turn()));
    let mut done = steps(Step::Looking, files.len(), progress);
    read_ahead(
        reader,
        &files.iter().collect::<Vec<_>>(),
        measured,
        |readings| {
            let mut expected = None;
            let mut looks = Vec::with_capacity(files.len());
            for file in files {
                let (size, look) = next(readings, seconds)?;
                let size = turned_size(size, reader.turn());
                let expected = *expected.get_or_insert(size);
                if size != expected {
                    return Err(Error::Size {
                        file: file.clone(),
                        size,
                        expected,
                    });
                }
                looks.push(look);
                done();
            }
            Ok((looks, expected.expect("there is at least one photo")))
        },
    )
}

/// What is known about the frames after the first look at them.
#[derive(Clone, Copy)]
struct Known<'a> {
    /// `None` for a plain stack.
    balance: Option<&'a Balance<'a>>,
    gaps: Option<&'a ShortGaps<'a>>,
    /// `None` if all frames stay as they are.
    camera_turns: Option<&'a CameraTurns>,
}

/// Stacks all photos on one kind of hardware.
fn run(
    mut stacker: Box<dyn Stacker>,
    files: &[PathBuf],
    reader: &Reader,
    known: Known,
    seconds: &mut StepSeconds,
    progress: &mut impl FnMut(Progress),
) -> Result<Result<(Picture, Option<Skyline>), Trouble>, Error> {
    let Known {
        balance,
        gaps,
        camera_turns,
    } = known;
    let mut done = steps(Step::Stacking, files.len(), progress);
    let shifts = |frame: usize| camera_turns.and_then(|turns| turns.shifts(frame));
    let mut night_glow = None;
    if let Some(balance) = balance {
        let chosen: Vec<_> = balance
            .night_frames
            .iter()
            .map(|&frame| &files[frame])
            .collect();
        let measured = |number, mut frame: Frame| {
            let shifts = shifts(balance.night_frames[number]);
            let glow = frame.turned_back(shifts.as_ref(), glow::measure);
            let share = balance.of_night_frame(number, &glow);
            (frame, shifts, share.taken_from(&glow), share)
        };
        let made = read_ahead(reader, &chosen, measured, |readings| {
            for _ in &chosen {
                let (frame, shifts, glow, share) = next(readings, seconds)?;
                let sum = night_glow
                    .take()
                    .map_or(glow.clone(), |sum: Coarse<3>| sum.plus(&glow));
                night_glow = Some(sum);
                let developed = measure(&mut seconds.developing, || {
                    stacker.develop(&frame, shifts.as_ref())
                });
                let added = developed.and_then(|()| {
                    measure(&mut seconds.making_the_night_sky, || {
                        stacker.add_to_night(&share)
                    })
                });
                if let Err(trouble) = added {
                    return Ok(Err(trouble));
                }
            }
            Ok(Ok(()))
        })?;
        if let Err(trouble) = made {
            return Ok(Err(trouble));
        }
    }
    let known_stars = balance.and_then(Balance::known_stars);
    let pieces = measure(&mut seconds.following_the_stars, || {
        Some(known_stars.as_ref()?.pieces_of_trails(reader.turn()))
    });
    let closest_sky = measure(&mut seconds.following_the_stars, || {
        ClosestSky::find(night_glow.as_ref()?, pieces.as_ref()?)
    });
    let look_again = |number, frame: &Frame| {
        let glow = balance.map(|_| glow::measure(frame));
        let share = match balance.zip(glow.as_ref()).zip(night_glow.as_ref()) {
            Some(((balance, glow), night)) => {
                balance.of_frame(number, glow, night, closest_sky.as_ref())
            }
            None => balance::plain(),
        };
        // Without a sky model nobody knows which spots are stars, so all count that can hardly be anything else.
        let is_star = |spot: &Star| match &known_stars {
            Some(known_stars) => known_stars.is_star(number, spot),
            None => !spot.can_be_a_bump,
        };
        let stars = balance
            .filter(|_| balance::needs_stars(&share))
            .map(|_| stars::places(frame, reader.turn(), is_star));
        let foreground = balance.zip(glow).zip(night_glow.as_ref());
        let foreground = foreground.zip(pieces.as_ref());
        let foreground = foreground.map(|(((balance, glow), night), pieces)| {
            let share = balance.of_foreground(number, &glow, night);
            let glimpse = Glimpse::of(frame, &glow, &share, &pieces[number]);
            (share, glimpse)
        });
        let gap = gaps.zip(balance).zip(night_glow.as_ref());
        let gap = gap.and_then(|((gaps, balance), night)| gaps.before(number, balance, night));
        (share, stars, foreground, gap)
    };
    let measured = |number, mut frame: Frame| {
        let shifts = shifts(number);
        let measured = frame.turned_back(shifts.as_ref(), |frame| look_again(number, frame));
        (frame, shifts, measured)
    };
    let mut evidence: Option<Evidence> = None;
    let stacked = read_ahead(
        reader,
        &files.iter().collect::<Vec<_>>(),
        measured,
        |readings| {
            for number in 0..files.len() {
                let (frame, shifts, measured) = next(readings, seconds)?;
                let (share, stars, foreground, gap) = measured;
                let mut add = || {
                    measure(&mut seconds.developing, || {
                        stacker.develop(&frame, shifts.as_ref())
                    })?;
                    if let Some((share, glimpse)) = &foreground {
                        measure(&mut seconds.averaging_the_foreground, || {
                            (evidence.get_or_insert_with(|| Evidence::new(glimpse))).add(glimpse);
                            stacker.add_to_foreground(share)
                        })?;
                    }
                    measure(&mut seconds.keeping_the_brightest, || {
                        stacker.keep_brightest(&share, stars.as_ref())
                    })?;
                    measure(&mut seconds.closing_the_gaps, || {
                        if let Some(gap) = &gap {
                            stacker.close_gap(gap)?;
                        }
                        if gaps.is_some_and(|gaps| gaps.is_closed_before(number + 1)) {
                            stacker.remember()?;
                        }
                        Ok(())
                    })
                };
                if let Err(trouble) = add() {
                    return Ok(Err(trouble));
                }
                done();
            }
            Ok(Ok(()))
        },
    )?;
    Ok(stacked.and_then(|()| {
        measure(&mut seconds.finishing, || {
            let Layers {
                night,
                foreground,
                trails,
                noise,
            } = stacker.finish()?;
            let found = evidence.zip(foreground).and_then(|(evidence, foreground)| {
                Some((evidence.skyline(&foreground, reader.turn())?, foreground))
            });
            let (skyline, foreground) = found.unzip();
            let picture = match night {
                Some(night) => {
                    finish::lay_over(night, trails, &noise, skyline.as_ref().zip(foreground))
                }
                None => trails,
            };
            Ok((picture.turned(reader.turn()), skyline))
        })
    }))
}

/// Waits for the next photo.
fn next<M>(
    readings: &mut dyn Iterator<Item = Reading<M>>,
    seconds: &mut StepSeconds,
) -> Result<M, Error> {
    let reading = measure(&mut seconds.waiting_for_photos, || readings.next());
    let reading = reading.expect("every photo is read");
    seconds.reading_photos += reading.seconds;
    seconds.measuring_photos += reading.measuring_seconds;
    reading.measured
}

/// Tells how far a step is: now, and whenever the function that it returns is called.
fn steps(step: Step, frames: usize, progress: &mut impl FnMut(Progress)) -> impl FnMut() {
    let mut frames_done = 0;
    let mut tell = move |frames_done| {
        progress(Progress {
            step,
            frames_done,
            frames,
        })
    };
    tell(0);
    move || {
        frames_done += 1;
        tell(frames_done);
    }
}

/// Adds the time that something takes to `seconds`.
fn measure<T>(seconds: &mut f64, work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = work();
    *seconds += started.elapsed().as_secs_f64();
    result
}

fn names(files: &[PathBuf]) -> Vec<String> {
    files.iter().map(|file| file_name(file)).collect()
}
