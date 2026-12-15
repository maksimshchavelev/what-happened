// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

mod domain;
mod network;
mod ui;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    pretty_env_logger::init();

    let wikidata_event_source = network::WikidataEventSource::new("ru");
    let state = Arc::new(domain::AppState::new(Arc::new(wikidata_event_source)));

    let window = MainWindow::new()?;
    ui::setup_all(&window, state);
    window.run()
}
