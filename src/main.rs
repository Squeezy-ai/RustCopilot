#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alerts;
mod app;
mod assistant;
mod bot;
mod cameras;
mod chat_commands;
mod companion;
mod config;
mod enemies;
mod genetics;
mod items;
mod knowledge;
mod power;
mod recycler;
mod servers;
mod theme;
mod timers;
mod tracker;
mod tweaks;

use anyhow::Context;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rustcopilotpro=info,warn".into()),
        )
        .init();

    let cfg = config::Config::load().context("failed to load config")?;
    let viewport = egui::ViewportBuilder::default()
        .with_title("RustCopilotPro")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([960.0, 600.0])
        .with_icon(theme::app_icon());

    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "RustCopilotPro",
        native,
        Box::new(move |cc| {
            theme::install_fonts(cc);
            Ok(Box::new(app::RustCopilotApp::new(cc, cfg)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {e}"))?;

    Ok(())
}
