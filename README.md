# Star Line

A free, open-source star-trail app for macOS, Windows and Linux.

Star Line turns a night of photos into a star-trail image, ready to finish in your photo editor. Everything runs on your own computer, with no tracking. The app goes online only to check for a new version, and only if you say yes.

**Status:** in development, with no release yet. So far a window and a command-line tool stack RAW, TIFF or JPEG photos into even trails over a dark sky, also if the night began at dusk or the settings were changed. Test shots and stray frames are left out by themselves, and a time line shows every frame and lets you decide otherwise ([how to try them](CONTRIBUTING.md#build-and-test)).

## Planned features

**0.1: a better basic stack**

- RAW files at high bit depth, plus TIFF and JPEG. Nikon is tested first; other brands should open but are marked as not tested yet
- Frames put in order automatically by capture time, with fallbacks when that's missing or wrong
- Even exposure across sequences that start in twilight or run into dawn
- Lens correction for every lens in the free [Lensfun](https://lensfun.github.io/) database (about 1,480), with a searchable list when the lens isn't recognised
- Alignment on the still foreground, for bumped or settling tripods
- Short gaps between frames closed automatically
- Long gaps filled only if you choose: one button for pauses, a separate button for the gaps clouds left, and a gap brush to fill broken trails where you paint
- A remove brush that takes out short pieces of trail and satellite streaks where you paint, and leaves long trails alone
- A clean foreground without passing headlights, and hot pixels removed
- 16-bit TIFF and JPEG export, with the sky, foreground and mask as separate files if you want them

**0.2:** satellite and aircraft streak removal, comet mode, video, and choosing which lights to keep in the foreground

**1.0:** Milky Way clean-up, smooth trails, colourful trails, and advanced noise reduction

## Computers

Apple silicon Macs on macOS 15 or newer, Windows 11, and recent Linux distributions, with 16 GB of memory. A graphics card helps but isn't required. The Windows and Linux versions are labelled as previews until they have been tested on real computers.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md): the workflow, test images, and how to follow it with or without a coding agent.

## Licence

[GPL-3.0-or-later](LICENSE). It contains [LibRaw](https://www.libraw.org), which reads the RAW files, used under the [LGPL 2.1](crates/libraw/LibRaw/LICENSE.LGPL). You may use, change and share Star Line, and if you share a changed version you share its source too. Please give a changed version a different name, so people can tell it from this one.
