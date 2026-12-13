// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::domain::EventSource;
use std::sync::Arc;

/// Global application state
pub struct AppState {
    /// Source of events to fetching it
    event_source: Arc<dyn EventSource>,
}

impl AppState {
    /// Create a new `AppState`
    pub fn new(event_source: Arc<dyn EventSource>) -> Self {
        AppState { event_source }
    }

    /// Get a reference to `EventSource`
    pub fn event_source(&self) -> &Arc<dyn EventSource> {
        &self.event_source
    }
}
