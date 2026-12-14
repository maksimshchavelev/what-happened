// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

/// Adapter for DatePicker
mod date_picker;
mod date_select_button;
mod event_service;

use std::sync::Arc;
use crate::MainWindow;
use crate::domain::AppState;

/// Configure the entire backend and all adapters for user interface elements
pub fn setup_all(ui: &MainWindow, state: Arc<AppState>) {
    date_picker::setup(ui);
    date_select_button::setup(ui);
    event_service::setup(ui, state);
}
