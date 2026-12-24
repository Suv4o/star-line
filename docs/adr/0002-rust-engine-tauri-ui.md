---
status: accepted; the viewer test below has passed on macOS, and on Windows and Linux in virtual machines. Real Windows and Linux computers are pending
---

# Build a Rust engine with a Tauri interface

The engine is a Rust library with a command-line tool, using wgpu for GPU work and a CPU path for machines without a usable GPU. The interface is TypeScript in Tauri 2. Decoding hundreds of RAW files is the slowest part of a stack, so a fast, parallel native engine matters most. A web interface fits our design system and is familiar to many contributors.

The open risk is showing a full-resolution photo in a webview, above all on Linux. Before any app code depends on Tauri, a test viewer must pan a 36-megapixel image at 100% zoom at 60 frames per second on an M1 Max Mac, and at 30 or more on Windows and Linux. If it fails, the engine stays and the interface moves to Qt/QML.

We develop on a Mac. On Windows and Linux the viewer first runs in virtual machines, where a pass counts and a slow result settles nothing, and then on volunteers' computers. Those two systems stay labelled as previews until real computers have passed.

**macOS result, 2026-12-22: pass.** On an M1 Max, a throwaway viewer panned a 36-megapixel image at 100% in a 3456 × 2104 pixel window at 59 to 60 frames per second, and at 55 to 57 with 8 of the 10 CPU cores busy. We counted frames in a recording of the window, because the page's own clock reported a perfect 60 even for versions that stuttered. What worked: the engine serves 512-pixel tiles, the page draws them with WebGL, and tile edges snap to whole screen pixels. A plain 2D canvas also reached 60 on an idle machine and is the fallback where WebGL has no GPU.

**Windows and Linux result, 2026-12-24: pass, in virtual machines.** They were tested with the app's first window instead of the throwaway viewer ([#4](https://github.com/Suv4o/star-line/issues/4)), so a little app code depended on Tauri before the test. The window can grow now.

The app ran in UTM 5.0.9 on the same M1 Max, with a Full HD screen: in Windows 11 26H2 (WebView2 159) and in Ubuntu 26.04.1 (GNOME on Wayland, WebKitGTK 2.52.6), both for ARM64. We moved a 36-megapixel stack, filmed the virtual machine's window from the Mac and counted the pictures that reached the screen. Each row has two films. "Pan" is a slow pan, a drag and a flick at 100%, made with mouse events. "Zoom" goes from 50% to 200%, with events that the page made itself. The numbers are pictures per second: the slowest to the fastest movement, and the worst single second.

| System | Graphics card | What draws | Pan | Worst second | Zoom | Worst second |
| --- | --- | --- | --- | --- | --- | --- |
| Windows | virtual | WebGL, on the card | 59 to 60 | 57 | 60 | 59 |
| Windows | none | 2D canvas, on the processor | 42 to 46 | 36 | 28 to 32 | 25 |
| Linux | virtual | 2D canvas, on the card, because this card has no WebGL 2 | 44 to 60 | 38 | 51 to 60 | 41 |
| Linux | none | WebGL, on the processor | 33 to 35 | 27 | 34 | 25 |

- **Without a graphics card there is little to spare.** Panning stays above 30 on average, but not in every second on Linux. Zooming on Windows is at the limit.
- **WebKitGTK hides the graphics card's name.** It says "Apple GPU" even when the processor does the work, so the page can't avoid WebGL made of software there, as it does on Windows. The 2D canvas is about as fast there: 32 to 38.
- **The processor made the stacks.** On UTM's virtual card the engine crashes inside Mesa's Vulkan driver for virtual cards (Venus), on both systems, so we switched that driver off. Whether the fault is Mesa's or wgpu's is open.
- **Not tested:** x86 computers, real graphics cards and their drivers, screens larger than Full HD, zooming with a touchpad, and panning while the app is working.

## Considered options

- **Rust engine with Qt/QML:** the fallback. [Gyroflow](https://github.com/gyroflow/gyroflow) ships this shape on all three systems.
- **C++ with Qt 6:** direct access to the C and C++ photo libraries, but harder for contributors to build and to keep memory-safe.
- **Python with PySide6:** good for prototypes, too heavy to package and ship.
