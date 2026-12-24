#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Signal NVIDIA Optimus & AMD Switchable Graphics drivers on Windows to select the dedicated GPU (dGPU).
#[cfg(target_os = "windows")]
#[no_mangle]
#[used]
pub static NvOptimusEnablement: u32 = 0x0000_0001;

#[cfg(target_os = "windows")]
#[no_mangle]
#[used]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1520.0, 940.0])
        .with_min_inner_size([1060.0, 680.0])
        .with_title("WateRust Net : v1.0.2 - untitled.epj");
    if let Some(icon) = waterust_net::ui::icons::load_window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let native_options = eframe::NativeOptions {
        hardware_acceleration: eframe::HardwareAcceleration::Required,
        multisampling: 4,
        viewport,
        ..Default::default()
    };

    let res = eframe::run_native(
        "WateRust Net",
        native_options,
        Box::new(|cc| Ok(Box::new(waterust_net::ui::app::EpanetApp::new(cc)))),
    );
    if res.is_ok() {
        std::process::exit(0);
    }
    res
}
