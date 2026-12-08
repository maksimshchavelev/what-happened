// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

mod ui;
mod domain;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    pretty_env_logger::init();

    let window = MainWindow::new()?;
    ui::setup_all(&window);
    window.run()
}
