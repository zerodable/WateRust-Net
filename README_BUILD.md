# WateRust Net — EPANET Rust Wrapper (v0.12.1)

Native desktop hydraulic modeling studio built in Rust (`eframe` / `egui` 0.29 + OpenGL `glow`) wrapping the official **OWA-EPANET 2.3** C solver with Pressure-Driven Analysis (PDA), GIS/CAD integration, streaming GeoTIFF/BigTIFF DEM & Orthophoto support, and interactive 2D/3D viewports.

## Prerequisites

1. **Rust Toolchain** (1.78+ recommended, MSVC target on Windows): https://rustup.rs
2. **C/C++ Compiler**:
   - **Windows:** Visual Studio Build Tools (Desktop development with C++).
   - **Linux:** `build-essential` (`gcc`/`clang`).
   - **macOS:** Xcode Command Line Tools (`xcode-select --install`).
3. **LLVM / `libclang`** (required by `bindgen` to generate EPANET C FFI bindings):
   - **Windows:** Install LLVM (`winget install LLVM.LLVM`) and set `LIBCLANG_PATH=C:\Program Files\LLVM\bin` if not auto-detected.
   - **Linux (Debian/Ubuntu):** `sudo apt install libclang-dev clang`
   - **macOS:** Included with Xcode Command Line Tools.

## Native OWA-EPANET Engine Setup

The distribution ZIP leaves `native/epanet/` empty so you can reuse your local OWA-EPANET 2.3 source tree:

1. Copy your existing `native/epanet/` folder (containing `include/`, `src/`, `src/util/`) into `epanet-rs/native/epanet/`, **or** clone it:
   ```powershell
   git clone --depth 1 https://github.com/OpenWaterAnalytics/EPANET.git native/epanet
   ```
2. If `native/epanet/` is left empty, the app still compiles in **Stub Mode** (UI preview without running simulations).

## Build & Run

```powershell
cd epanet-rs
cargo build --release
cargo run --release
```

## Security & Audit Checks (Recommended for CI)

```powershell
cargo audit
cargo deny check
```

## Third-Party Map Tiles Notice

Online Basemap tiles (OSM, Carto, Google) are provided for convenience and cached locally with TTL validation. If redistributing or using at scale, ensure compliance with each tile provider's Terms of Service and API licensing requirements.
