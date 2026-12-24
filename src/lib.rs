pub mod engine;
pub mod io;
pub mod model;
pub mod platform;
pub mod ui;

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: android_activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    platform::set_android_jni(app.vm_as_ptr(), app.activity_as_ptr());

    if let Some(dir) = app.internal_data_path().or_else(|| app.external_data_path()) {
        platform::set_android_data_dir(dir);
    }
    let tmp = platform::app_temp_dir();
    std::env::set_var("TMPDIR", &tmp);
    std::env::set_var("TEMP", &tmp);
    std::env::set_var("TMP", &tmp);
    let _ = std::env::set_current_dir(&tmp);

    let mut native_options = eframe::NativeOptions::default();
    native_options.multisampling = 2;
    native_options.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_android_app(app);
    }));

    let _ = eframe::run_native(
        "WateRust Net",
        native_options,
        Box::new(|cc| Ok(Box::new(ui::app::EpanetApp::new(cc)))),
    );
}
