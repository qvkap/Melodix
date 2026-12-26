mod app;
mod media;

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../public/icon.png")).unwrap();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_inner_size([1160., 740.])
            .with_min_inner_size([800., 530.]),
        ..Default::default()
    };
    eframe::run_native(
        "Melodix",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)?))),
    )
}
