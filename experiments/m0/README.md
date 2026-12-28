# M0: UI toolkit experiment

The same small editor surface built three ways, all drawing on the CPU:

- `own-layer`: winit + softbuffer + cosmic-text.
- `slint`: Slint's software renderer only.
- `combined`: Slint panels around our own text drawing, with a hidden native text field for input methods and screen readers. **This is the recommended approach.**

Each opens a file, then runs one script: idle, on/off blink, soft blink, 200 keystrokes, 300 scroll steps.

    cargo build --release
    ./target/release/m0-own-layer <large-file>
    ./target/release/m0-slint <large-file>
    SCRIPT=1 ./target/release/m0-combined <large-file>   # timed test
    ./target/release/m0-combined <file>                  # type in it yourself

Options for `combined`: `BRIDGE=line` keeps only the cursor's line in the hidden field, `BRIDGE_WIDE=1` makes that field full width, `TRACE=1` prints cursor moves.

Two rivals draw the same window and run the same timed test with `SCRIPT=1`:

- `floem`: Floem 0.3 on its CPU renderer.
- `qt`: Qt 6 Widgets in C++. Build with `g++ -O2 -fPIC -std=c++17 qt/main.cpp -o m0-qt $(pkg-config --cflags --libs Qt6Widgets)`.

Linux with X11 needs `libxkbcommon-x11-0`. For a machine without a display, run them under `Xvfb -screen 0 1366x768x24`. Results and their limits are in the plan on `docs/plan`.

This is throwaway code. Even `combined` cannot save, and does not handle new lines or mouse selection.
