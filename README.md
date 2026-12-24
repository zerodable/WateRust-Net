<div align="center">

<img src="icon.png" alt="WateRust Net Logo" width="96" />

# WateRust Net

**Modern Native Hydraulic Network Modeling Studio built in Rust & OWA-EPANET 2.3**

[![Version](https://img.shields.io/badge/version-v1.0.2-2563eb?style=for-the-badge)](https://github.com/zerodable/WateRust-Net/releases/latest)
[![Status](https://img.shields.io/badge/status-Under%20Development-d97706?style=for-the-badge)](#installation)
[![Rust](https://img.shields.io/badge/Rust-2021-orange?style=for-the-badge&logo=rust)](https://www.rust-lang.org/)
[![Solver](https://img.shields.io/badge/Engine-OWA--EPANET%202.3-0d9488?style=for-the-badge)](https://github.com/OpenWaterAnalytics/EPANET)
[![Tests](https://img.shields.io/badge/Unit%20Tests-35%20Passing-16a34a?style=for-the-badge)](#testing--verification)

<br/>

[![Download WateRust Net v1.0.2](https://img.shields.io/badge/⬇%20DOWNLOAD%20WATERUST%20NET%20v1.0.2-Windows%20Installer%20%7C%20Portable-16a34a?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/zerodable/WateRust-Net/releases/latest)

*Native 2D/3D water distribution modeling studio powered by the official OWA-EPANET 2.3 C solver — featuring GIS/CAD auto-pipe import, GeoTIFF DEM & online basemaps, automatic hydraulic zoning, and a 1:1 WYSIWYG DED Print Layout Studio.*

</div>

---

> [!NOTE]
> **Project Under Active Development** — WateRust Net `v1.0.2` is actively evolving. Bug reports, suggestions, and real-world engineering feedback are welcome.

## 📥 Installation

Download the latest release directly from the [**GitHub Releases Page**](https://github.com/zerodable/WateRust-Net/releases/latest):

| Platform | Availability | How to Get Started |
| :--- | :--- | :--- |
| **Windows (x64)** | ✅ **Installer & Portable** | Download the **Installer** (recommended) or **Portable** build from [**Releases**](https://github.com/zerodable/WateRust-Net/releases/latest) and run immediately — no external runtime required. |
| **Linux** | 🛠️ **Build from Source** | Compile locally via Cargo ([Build from Source](#build-from-source)) — *currently untested*. |
| **macOS** | 🛠️ **Build from Source** | Compile locally via Cargo ([Build from Source](#build-from-source)) — *currently untested*. |
| **Android** | 🚧 **Coming Soon** | Planned for a future release. |

---

## ⚖️ Comparison: WateRust Net vs EPANET vs WaterGEMS

An honest, fact-based comparison for practical water distribution engineering:

| Capability | **WateRust Net v1.0.2** | **EPANET Desktop (2.2 / 2.3)** | **WaterGEMS** |
| :--- | :--- | :--- | :--- |
| **Hydraulic Engine** | **Official OWA-EPANET 2.3 (C FFI)** — 100% standard results + PDA & Water Quality | Official EPANET engine | Proprietary solver (EPANET-compatible) |
| **Cost & Footprint** | **Free & Lightweight** (Installer / Portable native binary) | Free & Lightweight | Commercial enterprise license (high cost, heavy install) |
| **Rendering & Speed** | **Native Rust + GPU OpenGL** — smooth on thousands of nodes | Classic Win32 2D GUI | Heavyweight (.NET/GIS suite), slower startup & high RAM |
| **2D / 3D Terrain Viewport** | **Built-in 2D + Interactive 3D** (draped DEM, Orthophoto, Basemap, HGL Curtain, 3D Zones) | 2D schematic only | 2D native; 3D requires external GIS/CAD tools |
| **Basemap & DEM Integration** | **Built-in** (live OSM/Carto/Satellite tiles, GeoTIFF/BigTIFF DEM auto-elevation, GeoPDF/GeoTIFF backdrops) | Static backdrop image only | Supported via ArcGIS/QGIS/Bing integration |
| **Ground + Relative Elevation** | **Native per-node Z-offset** (pipe burial depth `< 0` & multi-story risers `> 0`) synced to solver & 3D | Single `Elevation` field | Single elevation field |
| **GIS / CAD Direct Import** | **Built-in Auto-Pipe Wizard** (DXF, KML/KMZ, GeoPackage, GeoJSON, CSV) with auto DN/material detection | `.inp` / `.net` only | Very strong (ModelBuilder, LoadBuilder, GIS sync) |
| **Print Layout & DED Kop** | **Built-in Print Layout Studio** (1:1 WYSIWYG, Kop DED, KPI cards, up to 1200 DPI PDF/PNG/JPEG) | Basic print / metafile copy | External layout via ArcMap/AutoCAD/MicroStation |
| **Hydraulic Analysis Helpers** | **Auto Hydraulic Zones** (Res/Tank/Valve), **Upstream–Downstream Trace**, **K Calculator**, **1:1 Fullscreen Charts** | Basic profile & graph | Extensive enterprise suite (Criticality, Darwin Calibrator/Designer, SCADA, Hammer) |

> **Summary:** Compared to classic **EPANET**, WateRust Net brings a GPU-accelerated 2D/3D studio, native GIS/CAD/DEM/Basemap workflow, automatic hydraulic zoning, and a DED Print Layout Studio while running the **exact same official OWA-EPANET 2.3 solver**. Compared to **WaterGEMS**, WateRust Net delivers instant native speed and an all-in-one lightweight workflow at zero license cost (while WaterGEMS remains the benchmark for large utility enterprise modules such as SCADA integration and genetic-algorithm optimization).

---

## 🌟 Highlights

- **Official OWA-EPANET 2.3 Engine (C FFI)**: Runs the genuine OWA-EPANET 2.3 solver directly inside Rust — supporting EPS, Pressure-Driven Analysis (PDA), FAVAD leakage emitters, Water Age, Chemical/Chlorine, Source Tracing, and multi-scenario modeling.
- **Ground Elevation + Relative Elevation**: Separate terrain elevation and Z-offset per node for buried pipes (`< 0 m`) or multi-story building risers (`> 0 m`), accurately coupled to both hydraulic pressure and 3D terrain height.
- **Interactive 3D Terrain Viewport**: Drapes live Online Basemaps, GeoTIFF Orthophotos, and DEM rasters onto a Gouraud-shaded 3D heightfield with cutaway plinth, SketchUp/F3D navigation, 3D HGL energy curtain, and 3D Hydraulic Zones.
- **Auto Hydraulic Zoning (Reservoir / Tank / Valve)**: Automatically delineates supply and pressure zones (including cascaded/overlapping PRV zones) on simulation run — clickable on 2D/3D maps to inspect node/customer counts, total pipe length, elevation, pressure, and flow statistics.
- **Upstream–Downstream Trace & K Calculator**: One-click hydraulic path tracing from source to farthest downstream node, plus a built-in fitting minor-loss ($K$) calculator applicable directly to map segments.
- **1:1 WYSIWYG Print Layout Studio (DED / ISO 7200)**: Dedicated studios for 2D/3D Canvas and EGL/HGL Longitudinal Profiles with formal DED Title Block (Kop), 2×3 KPI Model Summary cards, Hydraulic Summary, rotated framing control, and export up to **1200 DPI** (**PDF**, **Lossless PNG**, **JPEG**).
- **GIS / CAD Auto-Pipe Import**: Directly ingest **AutoCAD DXF**, **KML/KMZ**, **GeoPackage**, **GeoJSON**, **GeoTIFF/BigTIFF DEM**, and **GeoPDF** with automatic layer classification, diameter/material detection, and WGS84 ↔ Auto-UTM projection.
- **Fullscreen 1:1 WYSIWYG Time-Series Charts**: Expand any Node, Pipe, Valve (Before vs After Pressure), or Total Actual Demand chart with custom X/Y grid density and direct PDF/PNG/JPEG export.

---

## 📷 Screenshots

### 2D / 3D Workspace, DEM Integration & Hydraulic Zoning

| **2D Hydraulic Workspace** | **3D Simulated Plane & HGL Energy Curtain** |
| :---: | :---: |
| ![2D Workspace](snapshots/2d-workspace.png) | ![3D Workspace](snapshots/3d-workspace.png) |
| *Simulated network with live pressure labels, KPI summary cards, demand curve & active alarms.* | *GPU-rendered 3D network with pressure/velocity symbology and translucent HGL curtain.* |

| **3D DEM & Satellite Terrain Integration** | **Automatic Hydraulic Zoning (PRV Zones)** |
| :---: | :---: |
| ![DEM Integration](snapshots/dem-integration.png) | ![Hydraulic Zoning](snapshots/hydraulic-zoning.png) |
| *GeoTIFF DEM heightfield draped with live satellite basemap and per-node pressure labels.* | *Auto-delineated cascading/overlapping Valve Zones with node counts and flow overlays.* |

### Print Layout Studio (DED / ISO 7200), Profiles & Charts

| **DED Title Block (Kop) Layout Studio** | **Clean Sheet Export Layout (600 DPI)** |
| :---: | :---: |
| ![DED Drafting](snapshots/DED-Drafting.png) | ![DED Drafting Clean Sheet](snapshots/DED-drafting-2.png) |
| *1:1 WYSIWYG A4/A3 print studio with formal Kop DED, Model Summary KPI cards & Hydraulic Summary.* | *Frameless clean-sheet layout with customizable map labels, legend, north arrow & scale bar.* |

| **EGL / HGL Longitudinal Profile Layout** | **Fullscreen 1:1 Time-Series Chart** |
| :---: | :---: |
| ![EGL HGL Profile](snapshots/EGL-HGL-profile.png) | ![PRV Time-Series Chart](snapshots/node-chart.png) |
| *A3 @ 600 DPI longitudinal profile plotting ground elevation, HGL, EGL & pressure data table.* | *PRV Pressure Before vs After chart with custom X/Y grid density and PDF/PNG/JPEG export.* |

### GIS / CAD Auto-Pipe Import Workflows

**AutoCAD DXF → Hydraulic Network**

| 1. Source DXF (`Jalur Pipa_baru.dxf`) | 2. GIS / CAD Model Builder | 3. Imported Network |
| :---: | :---: | :---: |
| ![Source DXF](snapshots/dxf-willbe-imported.png) | ![DXF Model Builder](snapshots/dxf-model-builder.png) | ![Imported DXF Result](snapshots/hasil-import-dxf.png) |
| *Original CAD drawing with road & pipe layers.* | *Auto-skips non-pipe layers, detects pipe & junction points.* | *Auto-snapped & split into 299 nodes and 293 pipes.* |

**Google Earth KML → Auto-Georeferenced Network**

| 1. Source KML (Google Earth) | 2. GIS / CAD Model Builder | 3. Auto-Georeferenced Result |
| :---: | :---: | :---: |
| ![Source KML](snapshots/kml-willbe-imported.png) | ![KML Model Builder](snapshots/kml-model-builder.png) | ![Imported KML Result](snapshots/hasil-import-kml-auto-georeferenced.png) |
| *Raw tracked pipeline routes in Google Earth.* | *Maps diameter & elevation fields with custom attributes.* | *Aligned to live WGS84 basemap (52 nodes, 48 pipes).* |

---

## 🏗️ Architecture

```mermaid
flowchart LR
    UI["src/ui/\negui 2D Canvas · 3D Viewport\nInspector · Modals · Print Studio"]
    MODEL["src/model/\nNetwork · Scenarios · CRS/UTM\nZoning · Trace · HGL Profile"]
    IO["src/io/\n.epj · .inp/.net · GIS/CAD\nDEM/GeoTIFF · Export PDF/PNG/JPEG"]
    ENGINE["src/engine/\nSafe Rust FFI + Glossary"]
    C["native/epanet/\nOfficial OWA-EPANET 2.3 (C)"]

    UI --> MODEL
    UI --> IO
    UI --> ENGINE
    ENGINE --> C
    IO --> MODEL
```

```text
main/
├── Cargo.toml             # Package `waterust-net`
├── build.rs               # Compiles OWA-EPANET 2.3 C engine, icon resource & bindgen FFI
├── icon.png               # Application brand logo
├── icon.ico               # Windows executable & installer icon
├── native/epanet/         # Official OWA-EPANET 2.3 C source tree
└── src/
    ├── main.rs            # Desktop entry point (dGPU Optimus/PowerXpress hint)
    ├── lib.rs             # Core library exports
    ├── platform.rs        # Platform abstraction & native file dialogs
    ├── engine/            # OWA-EPANET 2.3 FFI solver & error glossary
    ├── model/             # Network data structures, CRS/UTM, Zoning, Trace, HGL
    ├── io/                # .epj, .inp, .net, GIS/CAD, DEM, Basemap, Print Export
    └── ui/                # 2D Canvas, 3D Viewport, Inspector, Charts, Tables, Modals
```

---

## 🛠️ Build from Source

For **Linux**, **macOS** (*untested*), or custom **Windows** builds:

### Prerequisites
1. **Rust Toolchain** (`1.78+`): [rustup.rs](https://rustup.rs)
2. **C/C++ Compiler**: Visual Studio Build Tools (Windows) · `build-essential` (Linux) · Xcode CLT (macOS)
3. **LLVM / `libclang`** (for `bindgen`): `winget install LLVM.LLVM` (Windows) · `sudo apt install libclang-dev clang` (Linux) · Xcode CLT (macOS)

### Compile & Run

```bash
# 1. (Only if native/epanet/ is empty) Fetch official OWA-EPANET 2.3 sources
git clone --depth 1 https://github.com/OpenWaterAnalytics/EPANET.git native/epanet

# 2. Build & run optimized release binary
cargo run --release
```

---

## 🧪 Testing & Verification

```bash
cargo test
```

---

## ⚠️ Third-Party Map Tiles Notice

Online Basemap tiles (OpenStreetMap, Carto, Satellite) are provided for convenience and cached locally with TTL validation. If redistributing or using at scale, ensure compliance with each tile provider's Terms of Service.

## 🙏 Acknowledgments

- **[Open Water Analytics (OWA-EPANET 2.3)](https://github.com/OpenWaterAnalytics/EPANET)** — Official hydraulic & water quality simulation engine.
- **[egui / eframe](https://github.com/emilk/egui)** — Native Rust immediate-mode GUI framework.

---

<div align="center">
Made with 🦀 Rust for Hydraulic & Water Resources Engineers
</div>
