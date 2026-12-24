// Bez tohohle by se na Windows vedle okna otevřela i černá konzole.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use acc_telemetrie::app::App;
use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ACC Telemetry")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([1000.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "ACC Telemetry",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, App::data_folder())))),
    )
}
