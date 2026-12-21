---
status: accepted, pending the viewer test below
---

# Build a Rust engine with a Tauri interface

The engine is a Rust library with a command-line tool, using wgpu for GPU work and a CPU path for machines without a usable GPU. The interface is TypeScript in Tauri 2. Decoding hundreds of RAW files is the slowest part of a stack, so a fast, parallel native engine matters most. A web interface fits our design system and is familiar to many contributors.

The open risk is showing a full-resolution photo in a webview, above all on Linux. Before any app code depends on Tauri, a test viewer must pan a 36-megapixel image at 100% zoom at 60 frames per second on an M1 Max Mac, and at 30 or more on Windows and Linux. If it fails, the engine stays and the interface moves to Qt/QML.

We develop on a Mac. On Windows and Linux the viewer first runs in virtual machines, where a pass counts and a slow result settles nothing, and then on volunteers' computers. Those two systems stay labelled as previews until real computers have passed.

## Considered options

- **Rust engine with Qt/QML:** the fallback. [Gyroflow](https://github.com/gyroflow/gyroflow) ships this shape on all three systems.
- **C++ with Qt 6:** direct access to the C and C++ photo libraries, but harder for contributors to build and to keep memory-safe.
- **Python with PySide6:** good for prototypes, too heavy to package and ship.
