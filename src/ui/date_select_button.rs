// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{DateSelectButtonAdapter, MainWindow};
use chrono::{Locale, NaiveDate};
use slint::{ComponentHandle, SharedString};

/// Setup `DatePickerAdapter`
pub(super) fn setup(ui: &MainWindow) {
    let adapter = ui.global::<DateSelectButtonAdapter>();
    adapter.on_date_localized_with_year(handle_date_localized_with_year);
    adapter.on_date_localized_without_year(handle_date_localized_without_year);
}

/// Handles `date-localized-with-year` callback from slint frontend
/// # Returns
/// `SharedString` with localized date
fn handle_date_localized_with_year(day: i32, month: i32, year: i32) -> SharedString {
    let Some(date) = NaiveDate::from_ymd_opt(year, month as u32, day as u32) else {
        log::error!("Failed to parse date {day}.{month}.{year}");
        return SharedString::default();
    };

    date.format_localized("%-e %B %-Y г.", Locale::ru_RU)
        .to_string()
        .into()
}

/// Handles `date-localized-without-year` callback from slint frontend
/// # Returns
/// `SharedString` with localized date
fn handle_date_localized_without_year(day: i32, month: i32) -> SharedString {
    let Some(date) = NaiveDate::from_ymd_opt(0, month as u32, day as u32) else {
        log::error!("Failed to parse date {day}.{month}.0000");
        return SharedString::default();
    };

    date.format_localized("%-e %B", Locale::ru_RU)
        .to_string()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_date_localized_with_year_test() {
        let date = handle_date_localized_with_year(7, 12, 2026);
        assert_eq!(date, SharedString::from("7 декабря 2026 г."));
    }

    #[test]
    fn handle_date_localized_without_year_test() {
        let date = handle_date_localized_without_year(7, 12);
        assert_eq!(date, SharedString::from("7 декабря"));
    }
}
