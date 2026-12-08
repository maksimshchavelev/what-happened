// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::domain::Event;
use async_trait::async_trait;
use chrono::NaiveDate;
use thiserror::Error;

type BoxedError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Allows you to fetch historical events from any source
#[async_trait]
pub trait EventSource: Send + Sync {
    /// Fetch historical events at specified `when` date with specific year
    /// # Returns
    /// `Vec` of `Event` struct if success, else `EventSourceError`
    async fn fetch_with_year(&self, when: NaiveDate) -> Result<Vec<Event>, EventSourceError>;

    /// Fetch historical events at specified `when` date. Year are ignored
    /// # Returns
    /// `Vec` of `Event` struct if success, else `EventSourceError`
    async fn fetch_without_year(&self, when: NaiveDate) -> Result<Vec<Event>, EventSourceError>;
}

/// Describes errors that may occur in `EventSource`
#[derive(Debug, Error)]
pub enum EventSourceError {
    #[error("Source unavailable")]
    Unavailable(#[source] Option<BoxedError>),

    #[error("Access denied")]
    AccessDenied(#[source] Option<BoxedError>),

    #[error("Failed to parse data")]
    ParsingError(#[source] Option<BoxedError>),

    #[error("Internal error: {0}")]
    InternalError(#[from] BoxedError),
}
