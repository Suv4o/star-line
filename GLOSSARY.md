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

**RAW file**:
What the camera's sensor recorded, before the camera made a picture of it. Every brand has its own kind, such as NEF for Nikon, and DNG is a common one.

**Details**:
What the camera wrote into a photo besides the picture: when it was taken, for how long, with which camera, and its counters.
_Avoid_: Metadata, EXIF

**Shutter count**:
How many photos the camera had ever taken when it took this one. It goes on when the clock is changed or photos are deleted.

**File number**:
The number of the camera's folder and of the file in it, such as 100 and 0042 for `DSC_0042.NEF` in `100ND800`. After 9999 the camera goes on at 0001, mostly in a new folder: that is a rollover.

**Capture time**:
When a frame's exposure started, by the camera's clock.

**Tested camera**:
A camera of a brand that Star Line has been tried with on real sequences, so far only Nikon. RAW files from other brands open if they can be read, and are marked "not tested yet".
_Avoid_: Supported

**Settings change**:
A place in a sequence where the photographer changed the exposure time, the aperture or the ISO, so the frames after it collected more or less light. The stars on both sides show by how much.
_Avoid_: Exposure change, ramp

**Frame cut short**:
A frame, or one of two in a row, with a shorter exposure than those around it, because somebody stopped the camera or started it by hand. It stays in the stack and its light is evened out, but it is no settings change.

**Night**:
All photos of one folder in the order they were taken, also those that aren't part of the sequence.

**Test shot**:
A photo taken while setting up, with different settings or timing from the sequence that follows it. Some are in the middle of a night, where the photographer tried new settings. It is left out unless the photographer brings it back.

**Stray frame**:
A photo in the same folder that isn't part of the sequence, such as a daylight picture taken the next morning. It is left out unless the photographer brings it back, and can still be the foreground frame.

**Left-out frame**:
A frame that stays in the sequence but isn't used in the stack, with the reason shown. The app or the photographer can leave a frame out or bring it back, and the photographer always wins.
_Avoid_: Deleted, rejected, removed

**Break**:
A place in a sequence where the camera didn't go straight on: a pause, missing frames, or both.
_Avoid_: Gap (that's in a trail)

**Pause**:
A time between two frames in which the camera took no photos, beyond the usual dead time.

**Timer**:
What sets off the camera again and again at the same interval, however long the exposures are: a remote, an app in a phone or the camera itself. The camera then rests longer after a short exposure, but that is no pause.
_Avoid_: Intervalometer

**Missing frame**:
A photo that the camera took and numbered between two frames, but that isn't in the folder.
_Avoid_: Left-out frame (that one is there, but not used), lost, dropped

**Clock change**:
A place in a sequence where the camera's clock was set, or lost its time, so the capture times before and after it don't go together.

**Duplicate**:
A photo that shows the same frame as another one in the folder: the same file again, or a DNG made from the RAW file. Only one of them is used.
_Avoid_: Copy (that's a smaller size of the finished picture)

**Project**:
The saved settings for one sequence, kept in its own file. It points to the photos and never contains or changes them.
_Avoid_: Session, catalogue

**Window**:
What the photographer sees of the app. It shows the picture and what the engine reports, and does no image work itself.
_Avoid_: GUI, frontend

**Time line**:
Every photo of the folder in the order it was taken, left-out frames included. The window draws it along the bottom, with the breaks, settings changes, clock changes and bumps between them, and a line below the frames of a drift.
_Avoid_: Filmstrip, sequence bar

**What the app noticed**:
The list in the window that says in plain words what the report found. A click on a line goes to its frame on the time line.
_Avoid_: Warnings, messages, log

**Report**:
What the engine found and did for one stack: the frames used, how their order was found and how sure it is, the breaks, clock changes and settings changes between them, how the camera moved, the frames that the night sky comes from, the sky model or why there is none, how much of the picture is sky, the time line, the frames it left out and those the photographer brought back, the cameras, the white balance, the files it ignored, what did the work and the time each step took. It is written next to the picture.
_Avoid_: Log, summary

### Camera movement

**Camera movement**:
How the camera turned during a sequence although it was meant to stand still. It moves the land and all the stars together. The land shows where the camera points in each frame, and the stars show how it moved from one frame to the next. It is measured in pixels, at the place in the picture where it shows the most.
_Avoid_: Shake (that blurs a single frame), misalignment

**Bump**:
Camera movement from one frame to the next: somebody bumped into the tripod, or changed the battery.
_Avoid_: Jump, knock

**Drift**:
Slow camera movement over many frames, such as on a tripod that sinks into sand. Nobody could see it from one frame to the next.
_Avoid_: Creep, sinking

**Straighten**:
To turn a frame back to where the camera pointed in most of the others. Frames that moved by less than about half a pixel stay as they are, because this costs a little sharpness.
_Avoid_: Align, register

**Crop**:
To cut off the edge that isn't in all frames after some of them were straightened. Everything that the report says about places in the picture is about the cropped one.

**Relief**:
How much brighter or darker each small piece of a frame is than what is around it, whatever the light. The land's relief stays the same all night, so it shows how the camera moved.
_Avoid_: Texture, features

**Fog**:
Fog or low cloud in front of the land. If it creeps past dark land, it looks as if the camera moved, but it doesn't take the stars along.
_Avoid_: Mist

### Trails

**Trail**:
The line a star draws across a sequence.
_Avoid_: Streak, star line

**Streak**:
The line a satellite, aircraft or meteor leaves in a frame.
_Avoid_: Trail

**Piece of trail**:
The part of a trail that one frame holds: as far as the star moved while the shutter was open.
_Avoid_: Streak

**Pole**:
A point that the sky seems to turn around, one in the north and one in the south. It can be outside the picture.

**Sky model**:
How the sky turned during a sequence and what the lens did with it, worked out from the stars alone: the poles, how far the sky had turned by each frame, and the lens. With it, a star seen in one frame can be placed in any other. Where the camera's clock shows a pause or was changed, or the stars contradict it, they tell how long that step really was. If they can't, to within about a pixel, the report lists the step as unconfirmed: there may have been clouds, or somebody moved the camera. It doesn't say which way is up or whether the camera was level, because that would tell how far north the photos were taken.
_Avoid_: Alignment, registration, calibration

**Run**:
Frames in a row whose steps are as long as usual by the camera's clock. Those that don't say when they were taken are in no run.

**Span**:
Frames whose times go together, because the clock or the stars connect them. The sky model knows how far the sky turned between any two of them. From one span to another, it only assumes it.

**Known star**:
A spot of light in a frame that is certainly a star, because the frames before and after it show it where the sky model says. Near the edge, where a star comes into the picture or leaves it, no other frame may be able to show it, and it counts too. In frames that are too bright or too noisy, only known stars are added to the stack. Deep in the land, in windows and notches, fewer of them are recognised. So other light is added there too, but less of it.

**Path**:
The line along which the sky model says a star went. The command can draw paths over the trails, to check the model by eye.
_Avoid_: Trail (that is what the photos show)

**Dead time**:
The time between the end of one frame's exposure and the start of the next.

**Short gap**:
A break in a trail caused only by the dead time between two consecutive frames, if that is no longer than their exposures. Otherwise the camera left out more of the trail than it recorded, and the gap is a long one.

**Join**:
The place in a trail where one frame ends and the next one begins. In a plain stack there is a short gap.

**Long gap**:
A break in a trail caused by a pause in shooting, missing frames, frames left out, cloud, or a dead time longer than the exposures.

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

**Glow**:
The light of the empty sky in a frame: dusk, moonlight, town lights, haze and the Milky Way. It changes slowly across the picture and from frame to frame, and is taken away before the brightest light is kept.
_Avoid_: Background, gradient, sky level

**Night sky**:
What the trails are laid over: the average of some frames from the darkest and clearest stretch of the sequence that collected enough light to show it. Without a skyline it covers the whole picture, the foreground included.
_Avoid_: Background, base

**Foreground**:
Everything in the picture that isn't sky, water included. In the finished picture it is the average of all dark frames, without what lit it up in some of them.
_Avoid_: Ground, landscape

**Land**:
The foreground without its water: hills, rocks, trees, houses, masts.

**Branch**:
A piece of land so thin that a star is on one side of it in one frame and on the other side in the next: a twig, but also a wire or a mast.

**Dark frame**:
A frame in which the land is about as bright as in the night sky's frames: not from the dusk, and not lit up by headlights or a torch. A frame can be dark in one part of the picture and lit in another.
_Avoid_: Using it for photos taken with the lens cap on

**Skyline**:
The line between the sky and the foreground. It is found from where stars were seen, how steady each part of the picture is, and edges. There is none without a sky model.
_Avoid_: Mask (that's only a file that shows the skyline to other programs), horizon (that's only where the land or the sea ends in the distance)

**Foreground frame**:
A frame the photographer picks to supply the foreground, in place of the usual average of the dark frames.

**Lens profile**:
The measurements used to correct one lens's distortion, dark corners and colour fringes.

**Stack**:
The single picture made by combining a sequence's frames.
_Avoid_: Composite, merge

**Tile**:
A square piece of the finished picture, 512 points wide. The window fetches and draws only the ones it needs.
_Avoid_: Strip (that's for working on a picture, not for showing it), chunk

**Copy**:
The finished picture at a smaller size, for showing it from further away. Each copy is half as wide and half as high as the one before.
_Avoid_: Level, thumbnail, preview

**100%**:
The zoom at which each point of the picture fills one point of the screen.
_Avoid_: Actual size, 1:1

**Surround**:
What the window shows around the picture: a neutral dark grey.
_Avoid_: Background, canvas

**Plain stack**:
A stack that only keeps the brightest light at each point, with nothing evened out, no glow taken away and no gaps closed. Better stacks are measured against it.

### RAW files

**Unpack**:
To read the numbers a RAW file holds, one per photosite, without changing them.
_Avoid_: Decode

**Develop**:
To turn the numbers in a photo into linear light. For a RAW file that takes black level, white balance, demosaicing and colour; for a TIFF or JPEG, only undoing the sRGB curve.
_Avoid_: Convert, process

**Photosite**:
One point on the sensor. Most sensors record only one colour at each.
_Avoid_: Pixel (that's a point of the finished picture, with all three colours)

**Black level**:
The number a photosite gives without any light.

**Cut-off at black**:
What some cameras do to values below the black level: they save them all as 0. Noise then only ever adds light, and a dark foreground turns purple unless that is undone.
_Avoid_: Clipping

**White balance**:
How strongly red, green and blue are multiplied so that white looks white. One is used for the whole sequence, so colours don't jump from frame to frame.

**Demosaicing**:
Working out the two colours a photosite didn't record from its neighbours.

### Hardware

**Graphics card**:
The part of a computer that works on many points at once, whether it is a card of its own or built into the processor. It develops and stacks the frames if there is one.
_Avoid_: GPU, adapter, device

**Processor**:
The part that does everything else, and all of the work if there is no graphics card. The picture is the same.
_Avoid_: CPU

**Strip**:
Some rows of the picture that are worked on in one go, because the whole picture is too large.
_Avoid_: Tile (that's for showing a finished picture), chunk

### Tests

**Made-up sequence**:
A sequence drawn by our own test code: known stars turning around a known pole, so the right answer is known.
_Avoid_: Synthetic, fake, mock

**Stand-in engine**:
What answers the window's page in place of the engine when the page is tested in a browser.
_Avoid_: Mock, fake
