// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

use chrono::NaiveDate;
use serde::Deserialize;

/// Represents historical event. Contains name of the event, description and date
#[derive(Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Event {
    /// Name of the event
    pub name: String,

    /// Detailed description of the event
    pub description: String,

    /// When event happened
    pub date: NaiveDate,
}
