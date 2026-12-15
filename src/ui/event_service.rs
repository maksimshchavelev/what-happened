// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::domain::AppState;
use crate::{Event, EventService, MainWindow};
use async_compat::CompatExt;
use scopeguard::defer;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::sync::Arc;

/// Setup backend of event service
pub(super) fn setup(ui: &MainWindow, state: Arc<AppState>) {
    let service = ui.global::<EventService>();
    let ui_weak = ui.as_weak();

    {
        let (state, ui_weak) = (state.clone(), ui_weak.clone());
        service.on_fetch_events_with_year(move |day, month, year| {
            fetch_events_with_year_handler(day, month, year, state.clone(), ui_weak.clone())
        });
    }

    {
        let (state, ui_weak) = (state.clone(), ui_weak.clone());
        service.on_fetch_events_without_year(move |day, month| {
            fetch_events_without_year_handler(day, month, state.clone(), ui_weak.clone())
        });
    }
}

/// Handles `fetch-events-with-year` slint callback
fn fetch_events_with_year_handler(
    day: i32,
    month: i32,
    year: i32,
    state: Arc<AppState>,
    ui: Weak<MainWindow>,
) {
    let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month as u32, day as u32) else {
        return log::error!("Failed to create date {day}.{month}.{year}");
    };

    let spawn_result = slint::spawn_local(
        async move {
            let Some(ui) = ui.upgrade() else {
                return log::warn!("Failed to upgrade weak ui from worker thread");
            };

            let event_service = ui.global::<EventService>();

            defer!(event_service.set_is_loading(false));
            event_service.set_is_loading(true);
            event_service.set_error(SharedString::default());
            
            log::info!("Fetching started");

            let events = state.event_source().fetch_with_year(date).await;

            let events = match events {
                Ok(result) => result,
                Err(e) => {
                    event_service.set_error(e.to_string().into());
                    return log::error!("Failed to fetch events with specific year: {e}");
                }
            };

            event_service.set_events_count(events.len() as i32);
            event_service.set_events(process_events(events, 20));

            log::info!("Events have been loaded and passed to the UI");
        }
        .compat(),
    );

    if let Err(e) = spawn_result {
        log::error!("Failed to spawn slint task: {e}");
    }
}

/// Handles `fetch-events-without-year` slint callback
fn fetch_events_without_year_handler(
    day: i32,
    month: i32,
    state: Arc<AppState>,
    ui: Weak<MainWindow>,
) {
    let Some(date) = chrono::NaiveDate::from_ymd_opt(0, month as u32, day as u32) else {
        return log::error!("Failed to create date {day}.{month}.0");
    };

    let spawn_result = slint::spawn_local(
        async move {
            let Some(ui) = ui.upgrade() else {
                return log::warn!("Failed to upgrade weak ui from worker thread");
            };

            let event_service = ui.global::<EventService>();

            defer!(event_service.set_is_loading(false));
            event_service.set_is_loading(true);
            event_service.set_error(SharedString::default());

            log::info!("Fetching started");

            let events = state.event_source().fetch_without_year(date).await;

            let events = match events {
                Ok(result) => result,
                Err(e) => {
                    event_service.set_error(e.to_string().into());
                    return log::error!("Failed to fetch events with any year: {e}");
                }
            };

            event_service.set_events_count(events.len() as i32);
            event_service.set_events(process_events(events, 20));

            log::info!("Events have been loaded and passed to the UI");
        }
        .compat(),
    );

    if let Err(e) = spawn_result {
        log::error!("Failed to spawn slint task: {e}");
    }
}

/// Process vector of events, split them to pages and return `Vec<ModelRc<Event>>`
/// # Return
/// `Vec<ModelRc<Event>>` to pass into slint frontend
fn process_events(
    events: Vec<crate::domain::Event>,
    events_per_page: usize,
) -> ModelRc<ModelRc<Event>> {
    let events: Vec<Event> = events
        .into_iter()
        .map(|e| Event {
            title: e.name.into(),
            description: e.description.clone().into(),
            short_description: e
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .into(),
            date: e.date.format("%d.%m.%Y").to_string().into(),
        })
        .collect();

    let events: Vec<ModelRc<Event>> = events
        .chunks(events_per_page)
        .map(<[Event]>::to_vec)
        .map(VecModel::from)
        .map(ModelRc::new)
        .collect();

    ModelRc::new(VecModel::from(events))
}
