# M0: UI toolkit experiment

The same small editor surface built twice, both drawing on the CPU: `own-layer` (winit + softbuffer + cosmic-text) and `slint` (Slint's software renderer). Each opens a file, then runs one script: idle, on/off blink, soft blink, 200 keystrokes, 300 scroll steps.

    cargo build --release
    ./target/release/m0-own-layer <large-file>
    ./target/release/m0-slint <large-file>

Linux with X11 needs `libxkbcommon-x11-0`. For a machine without a display, run them under `Xvfb -screen 0 1366x768x24`. Results and their limits are in the plan on `docs/plan`.

This is throwaway code. It has no real editing, input handling, or file saving.
