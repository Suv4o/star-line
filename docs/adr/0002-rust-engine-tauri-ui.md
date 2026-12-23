---
status: accepted; the viewer test below has passed on macOS, Windows and Linux are pending
---

# Build a Rust engine with a Tauri interface

The engine is a Rust library with a command-line tool, using wgpu for GPU work and a CPU path for machines without a usable GPU. The interface is TypeScript in Tauri 2. Decoding hundreds of RAW files is the slowest part of a stack, so a fast, parallel native engine matters most. A web interface fits our design system and is familiar to many contributors.

The open risk is showing a full-resolution photo in a webview, above all on Linux. Before any app code depends on Tauri, a test viewer must pan a 36-megapixel image at 100% zoom at 60 frames per second on an M1 Max Mac, and at 30 or more on Windows and Linux. If it fails, the engine stays and the interface moves to Qt/QML.

We develop on a Mac. On Windows and Linux the viewer first runs in virtual machines, where a pass counts and a slow result settles nothing, and then on volunteers' computers. Those two systems stay labelled as previews until real computers have passed.

**macOS result, 2026-12-22: pass.** On an M1 Max, a throwaway viewer panned a 36-megapixel image at 100% in a 3456 × 2104 pixel window at 59 to 60 frames per second, and at 55 to 57 with 8 of the 10 CPU cores busy. We counted frames in a recording of the window, because the page's own clock reported a perfect 60 even for versions that stuttered. What worked: the engine serves 512-pixel tiles, the page draws them with WebGL, and tile edges snap to whole screen pixels. A plain 2D canvas also reached 60 on an idle machine and is the fallback where WebGL has no GPU.

**Windows and Linux:** they are tested with the app's first window instead of the throwaway viewer ([#4](https://github.com/Suv4o/star-line/issues/4)), so a little app code depends on Tauri before the test. The window doesn't grow until they have passed.

## Considered options

- **Rust engine with Qt/QML:** the fallback. [Gyroflow](https://github.com/gyroflow/gyroflow) ships this shape on all three systems.
- **C++ with Qt 6:** direct access to the C and C++ photo libraries, but harder for contributors to build and to keep memory-safe.
- **Python with PySide6:** good for prototypes, too heavy to package and ship.
