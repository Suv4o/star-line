//! Develops and stacks frames on the processor.

use rayon::prelude::*;

use crate::Picture;
use crate::photo::Frame;
use crate::stack::{Stacker, Trouble};

#[derive(Default)]
pub(crate) struct Processor {
    developed: Option<Picture>,
    stack: Option<Picture>,
}

impl Stacker for Processor {
    fn develop(&mut self, frame: &Frame) -> Result<(), Trouble> {
        self.developed = Some(frame.develop());
        Ok(())
    }

    fn keep_brightest(&mut self) -> Result<(), Trouble> {
        let developed = self.developed.take().expect("a frame was developed");
        match &mut self.stack {
            None => self.stack = Some(developed),
            Some(stack) => {
                stack
                    .light
                    .par_iter_mut()
                    .zip(&developed.light)
                    .for_each(|(kept, light)| {
                        if brightness(*light) > brightness(*kept) {
                            *kept = *light;
                        }
                    })
            }
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<Picture, Trouble> {
        Ok(self.stack.expect("there is at least one frame"))
    }
}

/// How bright linear sRGB light looks (the Rec. 709 weights).
fn brightness([red, green, blue]: [f32; 3]) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}
