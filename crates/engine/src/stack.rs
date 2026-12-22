use std::path::PathBuf;
use std::time::Instant;

use crate::graphics_card::GraphicsCard;
use crate::photo::{Folder, Frame, Reader};
use crate::picture::turned_size;
use crate::processor::Processor;
use crate::read_ahead::read_ahead;
use crate::report::StepSeconds;
use crate::{Error, Picture, Project, Report, photo};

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

/// Makes the plain stack of a project's photos: the brightest light at each point.
///
/// `on` says what has to do the work. If it is `None`, the graphics card does it if there is one, and the
/// processor if there isn't or if the card can't finish.
pub fn stack(project: &Project, on: Option<Hardware>) -> Result<(Picture, Report), Error> {
    let started = Instant::now();
    let mut seconds = StepSeconds::default();
    let folder = photo::find(&project.photos)?;
    let reader = Reader::new(&folder)?;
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
            Some(run(Box::new(card), &folder, &reader, &mut seconds)?)
        }
        Err(trouble) => Some(Err(trouble)),
    };
    let (picture, trouble) = match on_card {
        Some(Ok(picture)) => (picture, None),
        on_card => {
            let trouble = on_card.and_then(Result::err).map(|Trouble(reason)| reason);
            if on == Some(Hardware::GraphicsCard) {
                let reason = trouble.unwrap_or_else(|| "none was found".to_owned());
                return Err(Error::GraphicsCard { reason });
            }
            graphics_card = None;
            let processor = Box::<Processor>::default();
            let picture = run(processor, &folder, &reader, &mut seconds)?;
            (picture.expect("the processor has no trouble"), trouble)
        }
    };
    let report = Report {
        version: Report::VERSION,
        frames_used: names(&folder.photos),
        files_ignored: names(&folder.others),
        cameras: reader.cameras().to_vec(),
        white_balance: reader.white_balance(),
        graphics_card,
        graphics_card_trouble: trouble,
        stacking_seconds: started.elapsed().as_secs_f64(),
        step_seconds: seconds,
    };
    Ok((picture, report))
}

/// Stacks all photos on one kind of hardware.
fn run(
    mut stacker: Box<dyn Stacker>,
    folder: &Folder,
    reader: &Reader,
    seconds: &mut StepSeconds,
) -> Result<Result<Picture, Trouble>, Error> {
    read_ahead(reader, &folder.photos, |frames| {
        let mut expected = None;
        for file in &folder.photos {
            let Some(reading) = measure(&mut seconds.waiting_for_photos, || frames.next()) else {
                break;
            };
            seconds.reading_photos += reading.seconds;
            let frame = reading.frame?;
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
        }
        Ok(measure(&mut seconds.finishing, || {
            Ok(stacker.finish()?.turned(reader.turn()))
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
    files
        .iter()
        .filter_map(|file| file.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}
