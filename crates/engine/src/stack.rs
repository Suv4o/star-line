use std::path::PathBuf;
use std::time::Instant;

use serde::Serialize;

use crate::graphics_card::GraphicsCard;
use crate::names::file_name;
use crate::photo::{Frame, Reader};
use crate::picture::turned_size;
use crate::processor::Processor;
use crate::read_ahead::read_ahead;
use crate::report::StepSeconds;
use crate::sequence::Sequence;
use crate::stars::Star;
use crate::{Error, Picture, Project, Report, photo, sky_model};

/// What does the work. The picture is the same either way, give or take the last digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hardware {
    GraphicsCard,
    Processor,
}

/// Develops the frames of a sequence and stacks them. Each kind of hardware has its own, and all of them
/// have to give the same picture.
pub(crate) trait Stacker {
    /// Turns a frame into light, for the next step.
    fn develop(&mut self, frame: &Frame) -> Result<(), Trouble>;

    /// Keeps whichever is brighter at each point: the stack so far or the frame developed last. The choice
    /// is made by brightness and takes all three colours together, because choosing per colour tints
    /// faint trails. Of two that are as bright as each other, the earlier one is kept.
    ///
    /// In very noisy photos the sky still takes on a slight tint, because the plain stack keeps the
    /// brightest noise at each point.
    fn keep_brightest(&mut self) -> Result<(), Trouble>;

    /// The finished stack, not turned upright yet.
    fn finish(self: Box<Self>) -> Result<Picture, Trouble>;
}

/// Why a graphics card can't go on.
#[derive(Debug)]
pub(crate) struct Trouble(pub String);

/// How far a stack is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// The frames that are in the stack already.
    pub frames_done: usize,
    /// All frames that will be in it.
    pub frames: usize,
}

/// Makes the plain stack of a project's photos: the brightest light at each point.
///
/// `on` says what has to do the work. If it is `None`, the graphics card does it if there is one, and the
/// processor if there isn't or if the card can't finish.
///
/// `progress` is told how far the stack is: at the start, and again after every frame. It starts over if
/// the processor has to take over from the graphics card.
pub fn stack(
    project: &Project,
    on: Option<Hardware>,
    mut progress: impl FnMut(Progress),
) -> Result<(Picture, Report), Error> {
    let started = Instant::now();
    let mut seconds = StepSeconds::default();
    let folder = photo::find(&project.photos)?;
    let sequence = Sequence::find(&folder.photos);
    let reader = Reader::new(&sequence.frames, folder.raw)?;
    let card = match on {
        Some(Hardware::Processor) => Ok(None),
        Some(Hardware::GraphicsCard) => GraphicsCard::start(true),
        None => GraphicsCard::start(false),
    };
    seconds.getting_ready = started.elapsed().as_secs_f64();

    let mut graphics_card = None;
    let on_card = match card {
        Ok(None) => None,
        Ok(Some(card)) => {
            graphics_card = Some(card.name().to_owned());
            Some(run(
                Box::new(card),
                &sequence.frames,
                &reader,
                &mut seconds,
                &mut progress,
            )?)
        }
        Err(trouble) => Some(Err(trouble)),
    };
    let ((picture, stars), trouble) = match on_card {
        Some(Ok(done)) => (done, None),
        on_card => {
            let trouble = on_card.and_then(Result::err).map(|Trouble(reason)| reason);
            if on == Some(Hardware::GraphicsCard) {
                let reason = trouble.unwrap_or_else(|| "none was found".to_owned());
                return Err(Error::GraphicsCard { reason });
            }
            graphics_card = None;
            let processor = Box::<Processor>::default();
            let done = run(
                processor,
                &sequence.frames,
                &reader,
                &mut seconds,
                &mut progress,
            )?;
            (done.expect("the processor has no trouble"), trouble)
        }
    };
    let frames_used = names(&sequence.frames);
    let (sky_model, no_sky_model_because) = measure(&mut seconds.following_the_stars, || {
        let size = [picture.width, picture.height].map(f64::from);
        match sky_model::find(&frames_used, &stars, &sequence.moments, size) {
            Ok(model) => (Some(model), None),
            Err(reason) => (None, Some(reason)),
        }
    });
    let report = Report {
        version: Report::VERSION,
        frames_used,
        order: sequence.order,
        breaks: sequence.breaks,
        clock_changes: sequence.clock_changes,
        frames_left_out: sequence.left_out,
        files_ignored: names(&folder.others),
        cameras: reader.cameras().to_vec(),
        white_balance: reader.white_balance(),
        sky_model,
        no_sky_model_because,
        graphics_card,
        graphics_card_trouble: trouble,
        stacking_seconds: started.elapsed().as_secs_f64(),
        step_seconds: seconds,
    };
    Ok((picture, report))
}

/// A stack, and the stars that were found in each of its frames.
type PictureAndStars = (Picture, Vec<Vec<Star>>);

/// Stacks all photos on one kind of hardware.
fn run(
    mut stacker: Box<dyn Stacker>,
    files: &[PathBuf],
    reader: &Reader,
    seconds: &mut StepSeconds,
    progress: &mut impl FnMut(Progress),
) -> Result<Result<PictureAndStars, Trouble>, Error> {
    let frames = files.len();
    progress(Progress {
        frames_done: 0,
        frames,
    });
    read_ahead(reader, files, |readings| {
        let mut expected = None;
        let mut stars = Vec::with_capacity(frames);
        for (index, file) in files.iter().enumerate() {
            let reading = measure(&mut seconds.waiting_for_photos, || readings.next())
                .expect("every photo is read");
            seconds.reading_photos += reading.seconds;
            seconds.measuring_stars += reading.measuring_seconds;
            let (frame, found) = reading.frame?;
            stars.push(found);
            let size = turned_size(frame.size(), reader.turn());
            let expected = *expected.get_or_insert(size);
            if size != expected {
                return Err(Error::Size {
                    file: file.clone(),
                    size,
                    expected,
                });
            }
            let done =
                measure(&mut seconds.developing, || stacker.develop(&frame)).and_then(|()| {
                    measure(&mut seconds.keeping_the_brightest, || {
                        stacker.keep_brightest()
                    })
                });
            if let Err(trouble) = done {
                return Ok(Err(trouble));
            }
            progress(Progress {
                frames_done: index + 1,
                frames,
            });
        }
        Ok(measure(&mut seconds.finishing, || {
            Ok((stacker.finish()?.turned(reader.turn()), stars))
        }))
    })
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
