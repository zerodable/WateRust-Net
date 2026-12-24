# Contributing to WateRust Net

Thank you for your interest in contributing to **WateRust Net**! Whether you are reporting a bug, suggesting a hydraulic modeling feature, improving translations (`EN` / `ID`), or submitting a Pull Request, your help is greatly appreciated.

---

## 🐛 Reporting Bugs

Before opening a new issue, please check existing issues to avoid duplicates. When filing a bug report, include:

1. **WateRust Net version** (e.g., `v1.0.0`) and **OS** (Windows / Linux / macOS).
2. **Clear steps to reproduce** the problem.
3. **Expected vs. actual behavior** (screenshots or minimal `.inp` / `.epj` sample files are very helpful).
4. **Simulation report / error message**, if the issue occurs during an EPANET run.

---

## 💡 Suggesting Features

Feature requests are welcome! Please describe:
- The **engineering or UX problem** you are trying to solve.
- How you envision the workflow inside WateRust Net.

---

## 🛠️ Development Setup

### Prerequisites
- **Rust** (`1.78+` via [rustup.rs](https://rustup.rs))
- **C/C++ Compiler** (MSVC Build Tools on Windows, `build-essential` on Linux, Xcode CLT on macOS)
- **LLVM / `libclang`** (required by `bindgen` for OWA-EPANET 2.3 FFI)

### Build & Test Locally

```bash
# Clone the repository
git clone <repository-url>
cd main

# Ensure official OWA-EPANET 2.3 sources exist in native/epanet/
# (Skip if already bundled in the repository)
git clone --depth 1 https://github.com/OpenWaterAnalytics/EPANET.git native/epanet

# Run the full test suite (all tests must pass before opening a PR)
cargo test

# Run the app in release mode
cargo run --release
```

---

## 📐 Guidelines & Core Principles

1. **Official Solver Integrity**: Hydraulic and water quality calculations **must** remain powered by the official **OWA-EPANET 2.3** C engine (`native/epanet/`). Do not replace solver physics with custom approximations.
2. **Tests Required**: Every bug fix or engineering calculation change should include or update unit tests in `cargo test`.
3. **Bilingual UI (`EN` / `ID`)**: New user-facing labels should use `crate::ui::i18n::tr("Teks Indonesia", "English Text")` so both languages stay complete.
4. **Keep PRs Focused**: One feature or fix per Pull Request, with a clear description of what changed and why.

---

## ⚖️ License

By contributing to WateRust Net, you agree that your contributions will be licensed under the **GNU General Public License v3.0 (GPL-3.0)**. See [LICENSE](LICENSE) for full details.
