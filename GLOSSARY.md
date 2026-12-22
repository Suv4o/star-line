# Star Line

Star Line turns one night's photos of the sky into a star-trail image. These are the project's words for the photos, the sky and the result.

## Language

### Photos

**Sequence**:
The photos from one shoot that belong together in one star-trail image.
_Avoid_: Series, set, batch

**Frame**:
One photo in a sequence: a RAW, TIFF or JPEG file.
_Avoid_: Sub, light, shot, exposure

**Test shot**:
A photo taken while setting up, with different settings or timing from the sequence that follows it.

**Stray frame**:
A photo in the same folder that isn't part of the sequence, such as a daylight picture taken the next morning.

**Left-out frame**:
A frame that stays in the sequence but isn't used in the stack, with the reason shown. The app or the photographer can leave a frame out or bring it back.
_Avoid_: Deleted, rejected, removed

**Project**:
The saved settings for one sequence, kept in its own file. It points to the photos and never contains or changes them.
_Avoid_: Session, catalogue

**Report**:
What the engine found and did for one stack: the frames used, the files it ignored and the time it took. It is written next to the picture.
_Avoid_: Log, summary

### Trails

**Trail**:
The line a star draws across a sequence.
_Avoid_: Streak, star line

**Streak**:
The line a satellite, aircraft or meteor leaves in a frame.
_Avoid_: Trail

**Dead time**:
The time between the end of one frame's exposure and the start of the next.

**Short gap**:
A break in a trail caused only by the dead time between two consecutive frames.

**Long gap**:
A break in a trail caused by a pause in shooting, missing frames, frames left out, or cloud.

**Gap brush**:
The brush that fills long gaps where the photographer paints, using light from the sequence's own frames.

**Remove brush**:
The brush that takes out short pieces of trail and streaks where the photographer paints, and leaves long trails alone.

**Comet mode**:
Trails that start thin and faint and end thick and bright.
_Avoid_: Comet stacking (in astronomy, aligning frames on a real comet)

### Picture

**Sky**:
The part of the picture where stars move.

**Foreground**:
Everything in the picture that isn't sky, water included.
_Avoid_: Ground, landscape

**Foreground frame**:
A frame the photographer picks to supply the foreground, in place of the usual average of the dark frames.

**Lens profile**:
The measurements used to correct one lens's distortion, dark corners and colour fringes.

**Stack**:
The single picture made by combining a sequence's frames.
_Avoid_: Composite, merge

**Plain stack**:
A stack that only keeps the brightest light at each point, with no gaps closed and nothing corrected. Better stacks are measured against it.

### Tests

**Made-up sequence**:
A sequence drawn by our own test code: known stars turning around a known pole, so the right answer is known.
_Avoid_: Synthetic, fake, mock
