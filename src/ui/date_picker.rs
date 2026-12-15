// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{CalendarDay, DatePickerAdapter, MainWindow};
use chrono::{Datelike, Days, Utc};
use slint::ModelExt;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// Maximum event year
const MAX_YEAR: i32 = 2013;

/// Configure the backend for DatePicker
pub(super) fn setup(ui: &MainWindow) {
    let adapter = ui.global::<DatePickerAdapter>();

    adapter.on_days_model(days_model_handler);
    adapter.on_weekdays_model(weekdays_model_handler);
    adapter.on_years_model(years_model_handler);

    adapter.on_current_day(|| Utc::now().date_naive().day() as i32);
    adapter.on_current_month(|| Utc::now().date_naive().month() as i32);
    adapter.on_current_year(|| Utc::now().date_naive().year().clamp(0, MAX_YEAR));
}

/// Builds a model of days based on the selected month and year. For dropdown
/// # Returns
/// `ModelRc<SharedString>` to pass it into slint frontend
fn days_model_handler(month: i32, year: i32) -> ModelRc<SharedString> {
    let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month as u32, 1) else {
        log::error!("Failed to create NaiveDate from '01.{month}.{year}' date");
        return ModelRc::default();
    };

    let days: Vec<SharedString> = (1..=date.num_days_in_month())
        .map(|value| SharedString::from(value.to_string()))
        .collect();

    ModelRc::new(VecModel::from(days))
}

/// Builds a model of days based on the selected month and year. For table (may contains empty strings)
/// # Returns
/// `ModelRc<CalendarDay>` to pass it into slint frontend
fn weekdays_model_handler(month: i32, year: i32) -> ModelRc<CalendarDay> {
    let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month as u32, 1) else {
        log::error!("Failed to create NaiveDate from '01.{month}.{year}' date");
        return ModelRc::default();
    };

    let offset = date.weekday().num_days_from_monday();

    let Some(grid_start) = date.checked_sub_days(Days::new(offset as u64)) else {
        log::error!("Failed to subtract {offset} days from date {date}");
        return ModelRc::default();
    };

    let days: Vec<CalendarDay> = grid_start
        .iter_days()
        .take(42)
        .map(|grid_date| CalendarDay {
            day: grid_date.day() as i32,
            is_current_month: grid_date.month() == date.month(),
        })
        .collect();

    ModelRc::new(VecModel::from(days))
}

/// Build a model covering all years from year 0 to the current year
/// # Returns
/// `ModelRc<SharedString>` to pass it into slint frontend
fn years_model_handler() -> ModelRc<SharedString> {
    ModelRc::new(
        (MAX_YEAR as usize + 1)
            .map(move |index| SharedString::from((MAX_YEAR - index).to_string())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    #[test]
    fn days_model_handler_test() {
        let model = days_model_handler(2, 2024);

        assert_eq!(model.row_count(), 29);

        let actual: Vec<SharedString> = model.iter().collect();
        let expected: Vec<SharedString> = (1..=29)
            .map(|value| SharedString::from(value.to_string()))
            .collect();

        assert_eq!(actual, expected);
    }

    #[test]
    fn weekdays_model_handler_test() {
        let model = weekdays_model_handler(12, 2026);

        assert_eq!(
            model.row_count(),
            42 /* 7 days * 6 columns = 42 records */
        );

        let day = |day, is_current_month| CalendarDay {
            day,
            is_current_month,
        };

        let expected: Vec<CalendarDay> = std::iter::once(day(30, false))
            .chain((1..=31).map(|d| day(d, true)))
            .chain((1..=10).map(|d| day(d, false)))
            .collect();

        let actual: Vec<CalendarDay> = model.iter().collect();

        assert_eq!(expected, actual);
    }
}
