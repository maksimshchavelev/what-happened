// Copyright (C) 2026 Maksim Shchavelev <maksimshchavelev@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::domain::{Event, EventSource, EventSourceError};
use async_trait::async_trait;
use chrono::{DateTime, Datelike, NaiveDate};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io;
use std::time::Duration;

/// Wikidata Query Service endpoint using the QLever backend.
const SPARQL_ENDPOINT: &str = "https://query-next.wikidata.org/sparql";

/// Maximum execution time allowed for a SPARQL query.
const QUERY_TIMEOUT: &str = "30s";

/// Maximum duration of an HTTP request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(40);

/// Maximum number of Wikipedia articles requested in one API call.
const WIKIPEDIA_BATCH_SIZE: usize = 20;

/// Maximum number of events returned by a single query.
const EVENT_LIMIT: usize = 1000;

/// SPARQL prefixes used by every query.
const SPARQL_PREFIXES: &str = r#"
PREFIX wd:     <http://www.wikidata.org/entity/>
PREFIX wdt:    <http://www.wikidata.org/prop/direct/>
PREFIX rdfs:   <http://www.w3.org/2000/01/rdf-schema#>
PREFIX schema: <http://schema.org/>
PREFIX xsd:    <http://www.w3.org/2001/XMLSchema#>
"#;

/// An event source that retrieves historical events from Wikidata.
///
/// Event names and descriptions are retrieved exclusively in the configured
/// language. Wikipedia is used to provide more detailed event descriptions.
///
/// Dates are obtained from P585 (point in time) or P580 (start time).
/// Events with both properties are consolidated into a single result.
pub struct WikidataEventSource {
    client: reqwest::Client,

    /// Language code used for event names, descriptions and Wikipedia articles.
    language: String,
}

/// An event waiting for Wikipedia description enrichment.
struct PendingEvent {
    /// Parsed event.
    event: Event,

    /// Wikipedia article associated with the event.
    article: Option<WikipediaArticle>,
}

/// Reference to a Wikipedia article.
struct WikipediaArticle {
    /// MediaWiki API endpoint.
    api_url: String,

    /// Wikipedia article title.
    title: String,
}

impl WikidataEventSource {
    /// Creates a new Wikidata event source.
    ///
    /// The specified language is used without an English fallback.
    ///
    /// # Examples
    ///
    /// ```
    /// let source = WikidataEventSource::new("ru");
    /// ```
    pub fn new(language: impl Into<String>) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("failed to build reqwest client");

        Self {
            client,
            language: language.into().trim().to_ascii_lowercase(),
        }
    }

    /// Executes a SPARQL query and enriches its results using Wikipedia.
    ///
    /// Only labels and descriptions in the configured language are accepted.
    ///
    /// Network failures, request timeouts, rate limits and server-side HTTP
    /// errors are reported as `EventSourceError::Unavailable`.
    ///
    /// Authentication and authorization failures are reported as
    /// `EventSourceError::AccessDenied`.
    ///
    /// Invalid SPARQL JSON responses are reported as
    /// `EventSourceError::ParsingError`.
    async fn run_query(&self, query: &str) -> Result<Vec<Event>, EventSourceError> {
        let response = self
            .client
            .get(SPARQL_ENDPOINT)
            .query(&[("query", query), ("timeout", QUERY_TIMEOUT)])
            .header(reqwest::header::ACCEPT, "application/sparql-results+json")
            .header(
                reqwest::header::USER_AGENT,
                "what-happened (mailto:maksimshchavelev@gmail.com)",
            )
            .send()
            .await
            .map_err(|error| EventSourceError::Unavailable(Some(Box::new(error))))?;

        let status = response.status();

        if !status.is_success() {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);

            let body = response.bytes().await.unwrap_or_default();

            let details = serde_json::from_slice::<WikidataHttpError>(&body)
                .ok()
                .map(|error| {
                    [error.error_type, error.message]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(": ")
                })
                .filter(|details| !details.is_empty());

            let mut message = format!("Wikidata SPARQL returned HTTP {status}");

            if let Some(details) = details {
                message.push_str(": ");
                message.push_str(&details);
            }

            if let Some(retry_after) = retry_after {
                message.push_str(&format!("; retry after {retry_after}"));
            }

            let source: Box<dyn std::error::Error + Send + Sync> =
                Box::new(io::Error::other(message));

            return match status {
                reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
                    Err(EventSourceError::AccessDenied(Some(source)))
                }

                reqwest::StatusCode::REQUEST_TIMEOUT | reqwest::StatusCode::TOO_MANY_REQUESTS => {
                    Err(EventSourceError::Unavailable(Some(source)))
                }

                _ if status.is_server_error() => Err(EventSourceError::Unavailable(Some(source))),

                _ => Err(EventSourceError::InternalError(source)),
            };
        }

        let data: SparqlResponse = response
            .json()
            .await
            .map_err(|error| EventSourceError::ParsingError(Some(Box::new(error))))?;

        let mut pending_events = Vec::with_capacity(data.results.bindings.len());

        for binding in data.results.bindings {
            let (Some(label), Some(date_value)) = (binding.event_label, binding.date) else {
                continue;
            };

            if label.value.trim().is_empty() {
                continue;
            }

            let Some(date) = parse_wikidata_date(&date_value.value) else {
                continue;
            };

            let article = binding
                .article
                .zip(binding.article_title)
                .and_then(|(url, title)| {
                    Some(WikipediaArticle {
                        api_url: wikipedia_api_url(&url.value)?,
                        title: title.value,
                    })
                });

            let description = binding
                .event_description
                .map(|value| value.value)
                .unwrap_or_default();

            pending_events.push(PendingEvent {
                event: Event {
                    name: label.value,
                    description,
                    date,
                },
                article,
            });
        }

        let wikipedia_descriptions = self.fetch_wikipedia_descriptions(&pending_events).await;

        let mut events = Vec::with_capacity(pending_events.len());

        for mut pending in pending_events {
            if let Some(article) = &pending.article {
                let key = (
                    article.api_url.clone(),
                    normalize_wikipedia_title(&article.title),
                );

                if let Some(description) = wikipedia_descriptions.get(&key) {
                    pending.event.description = description.clone();
                }
            }

            pending.event.name = capitalize_first(&pending.event.name);
            pending.event.description = capitalize_first(&pending.event.description);

            events.push(pending.event);
        }

        events.sort_by(|left, right| {
            right
                .date
                .cmp(&left.date)
                .then_with(|| left.name.cmp(&right.name))
        });

        Ok(events)
    }

    /// Retrieves descriptions for available Wikipedia articles.
    ///
    /// Articles are grouped by their API endpoints and requested in batches.
    /// Each request retrieves complete article introductions.
    ///
    /// Errors are ignored because Wikipedia enrichment is optional.
    async fn fetch_wikipedia_descriptions(
        &self,
        events: &[PendingEvent],
    ) -> HashMap<(String, String), String> {
        let mut titles_by_endpoint: HashMap<String, HashSet<String>> = HashMap::new();

        for pending in events {
            let Some(article) = &pending.article else {
                continue;
            };

            titles_by_endpoint
                .entry(article.api_url.clone())
                .or_default()
                .insert(article.title.clone());
        }

        let mut descriptions: HashMap<(String, String), String> = HashMap::new();

        for (api_url, title_set) in titles_by_endpoint {
            let mut titles: Vec<String> = title_set.into_iter().collect();
            titles.sort_unstable();

            for batch in titles.chunks(WIKIPEDIA_BATCH_SIZE) {
                let extracts = match self.fetch_wikipedia_extracts(&api_url, batch).await {
                    Ok(extracts) => extracts,
                    Err(_) => continue,
                };

                for (title, description) in extracts {
                    descriptions.insert((api_url.clone(), title), description);
                }
            }
        }

        descriptions
    }

    /// Retrieves complete introductions for the specified Wikipedia articles.
    ///
    /// Up to twenty articles can be requested in a single MediaWiki API call.
    /// No character or sentence limit is applied.
    async fn fetch_wikipedia_extracts(
        &self,
        api_url: &str,
        titles: &[String],
    ) -> Result<HashMap<String, String>, EventSourceError> {
        let mut extracts = HashMap::new();

        for batch in titles.chunks(WIKIPEDIA_BATCH_SIZE) {
            let titles_parameter = batch.join("|");

            let response = self
                .client
                .get(api_url)
                .query(&[
                    ("action", "query"),
                    ("prop", "extracts"),
                    ("explaintext", "1"),
                    ("exintro", "1"),
                    ("exlimit", "max"),
                    ("titles", titles_parameter.as_str()),
                    ("format", "json"),
                    ("formatversion", "2"),
                ])
                .header(
                    reqwest::header::USER_AGENT,
                    "what-happened (mailto:maksimshchavelev@gmail.com)",
                )
                .send()
                .await
                .map_err(|error| EventSourceError::Unavailable(Some(Box::new(error))))?;

            let status = response.status();

            if !status.is_success() {
                return Err(classify_http_error(
                    status,
                    response.headers().get(reqwest::header::RETRY_AFTER),
                ));
            }

            let data: WikipediaResponse = response
                .json()
                .await
                .map_err(|error| EventSourceError::ParsingError(Some(Box::new(error))))?;

            if let Some(error) = data.error {
                let message = format!(
                    "Wikipedia API error {}: {}",
                    error.code,
                    error.info.unwrap_or_default(),
                );

                let source: Box<dyn std::error::Error + Send + Sync> =
                    Box::new(io::Error::other(message));

                return match error.code.as_str() {
                    "maxlag" | "ratelimited" | "readonly" => {
                        Err(EventSourceError::Unavailable(Some(source)))
                    }

                    "readapidenied" | "permissiondenied" => {
                        Err(EventSourceError::AccessDenied(Some(source)))
                    }

                    _ => Err(EventSourceError::InternalError(source)),
                };
            }

            let Some(query) = data.query else {
                return Err(EventSourceError::ParsingError(Some(Box::new(
                    io::Error::other("Wikipedia API response does not contain query results"),
                ))));
            };

            let mut aliases = HashMap::new();

            for mapping in query.normalized.into_iter().chain(query.redirects) {
                aliases.insert(
                    normalize_wikipedia_title(&mapping.from),
                    normalize_wikipedia_title(&mapping.to),
                );
            }

            let mut page_extracts = HashMap::new();

            for page in query.pages {
                let Some(extract) = page.extract else {
                    continue;
                };

                if extract.trim().is_empty() {
                    continue;
                }

                page_extracts.insert(normalize_wikipedia_title(&page.title), extract);
            }

            for title in batch {
                let requested_title = normalize_wikipedia_title(title);

                let resolved_title = resolve_wikipedia_title(&requested_title, &aliases);

                if let Some(extract) = page_extracts.get(&resolved_title) {
                    extracts.insert(requested_title, extract.clone());
                }
            }
        }

        Ok(extracts)
    }
    
    /// Build WikiData query
    /// # Returns
    /// `String` with query
    fn build_query(&self, when: NaiveDate, year: Option<i32>) -> String {
        use chrono::{Datelike, NaiveDate, Utc};

        let current_year = Utc::now().date_naive().year();

        let date_filter = match year {
            Some(year) if year <= current_year => {
                match NaiveDate::from_ymd_opt(year, when.month(), when.day()) {
                    Some(start_date) => {
                        match start_date.succ_opt() {
                            Some(end_date) => format!(
                                r#"
                            FILTER(
                                ?dateValue >= "{}T00:00:00Z"^^xsd:dateTime &&
                                ?dateValue < "{}T00:00:00Z"^^xsd:dateTime
                            )
                            "#,
                                start_date, end_date
                            ),
                            None => "FILTER(false)".to_owned(),
                        }
                    }
                    None => "FILTER(false)".to_owned(),
                }
            }

            Some(_) => "FILTER(false)".to_owned(),

            None => format!(
                r#"
            FILTER(
                MONTH(?dateValue) = {} &&
                DAY(?dateValue) = {} &&
                YEAR(?dateValue) <= {}
            )
            "#,
                when.month(),
                when.day(),
                current_year
            ),
        };

        format!(
            r#"
        PREFIX wd: <http://www.wikidata.org/entity/>
        PREFIX wdt: <http://www.wikidata.org/prop/direct/>
        PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
        PREFIX schema: <http://schema.org/>
        PREFIX xsd: <http://www.w3.org/2001/XMLSchema#>

        SELECT
            ?event
            (?sampledLabel AS ?eventLabel)
            ?eventDescription
            ?date
            ?article
            ?articleTitle
        WHERE {{
            {{
                SELECT
                    ?event
                    (MAX(?dateValue) AS ?date)
                    (SAMPLE(?eventLabel) AS ?sampledLabel)
                WHERE {{
                    ?event (wdt:P585|wdt:P580) ?dateValue .
                    {date_filter}

                    ?event rdfs:label ?eventLabel .
                    FILTER(LANG(?eventLabel) = "{language}")

                    ?event wdt:P31/wdt:P279* wd:Q1190554 .

                    FILTER NOT EXISTS {{
                        ?event wdt:P31/wdt:P279* wd:Q47150325 .
                    }}
                }}
                GROUP BY ?event
                ORDER BY DESC(?date)
                LIMIT {event_limit}
            }}

            OPTIONAL {{
                ?event schema:description ?eventDescription .
                FILTER(LANG(?eventDescription) = "{language}")
            }}

            OPTIONAL {{
                ?article
                    schema:about ?event ;
                    schema:inLanguage "{language}" ;
                    schema:isPartOf ?wiki ;
                    schema:name ?articleTitle .

                FILTER(LANG(?articleTitle) = "{language}")
                FILTER(CONTAINS(STR(?wiki), ".wikipedia.org/"))
            }}
        }}
        ORDER BY DESC(?date)
        "#,
            date_filter = date_filter,
            language = self.language,
            event_limit = EVENT_LIMIT,
        )
    }
}

#[async_trait]
impl EventSource for WikidataEventSource {
    /// Fetches events that occurred on the specified calendar date.
    async fn fetch_with_year(&self, when: NaiveDate) -> Result<Vec<Event>, EventSourceError> {
        let query = self.build_query(when, Some(when.year()));

        self.run_query(&query).await
    }

    /// Fetches events that occurred on the specified month and day,
    /// regardless of their year.
    async fn fetch_without_year(&self, when: NaiveDate) -> Result<Vec<Event>, EventSourceError> {
        let query = self.build_query(when, None);

        self.run_query(&query).await
    }
}

/// Parses a Wikidata date value into a `NaiveDate`.
///
/// Positive years may contain a leading plus sign, which is not accepted
/// by all RFC 3339 parsers.
fn parse_wikidata_date(value: &str) -> Option<NaiveDate> {
    let normalized = value.strip_prefix('+').unwrap_or(value);

    if let Ok(date_time) = DateTime::parse_from_rfc3339(normalized) {
        return Some(date_time.date_naive());
    }

    let date_part = normalized
        .split_once('T')
        .or_else(|| normalized.split_once('t'))
        .map_or(normalized, |(date, _)| date);

    NaiveDate::parse_from_str(date_part, "%Y-%m-%d").ok()
}

/// Creates a MediaWiki API endpoint from a Wikipedia article URL.
fn wikipedia_api_url(article_url: &str) -> Option<String> {
    let url = reqwest::Url::parse(article_url).ok()?;

    if url.scheme() != "https" {
        return None;
    }

    let host = url.host_str()?;

    if !host.ends_with(".wikipedia.org")
        || host.len() <= ".wikipedia.org".len()
        || !url.path().starts_with("/wiki/")
    {
        return None;
    }

    Some(format!("https://{host}/w/api.php"))
}

/// Normalizes a Wikipedia title for case-insensitive comparison.
fn normalize_wikipedia_title(title: &str) -> String {
    title
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Resolves a Wikipedia title through normalization and redirect mappings.
fn resolve_wikipedia_title(title: &str, aliases: &HashMap<String, String>) -> String {
    let mut resolved = title.to_owned();

    for _ in 0..8 {
        let Some(next) = aliases.get(&resolved) else {
            break;
        };

        if *next == resolved {
            break;
        }

        resolved = next.clone();
    }

    resolved
}

/// Capitalizes the first alphabetic character of a string.
///
/// Unicode uppercase conversion is supported.
fn capitalize_first(value: &str) -> String {
    let value = value.trim();

    let Some((index, character)) = value
        .char_indices()
        .find(|(_, character)| character.is_alphabetic())
    else {
        return value.to_owned();
    };

    let mut result = String::with_capacity(value.len());

    result.push_str(&value[..index]);
    result.extend(character.to_uppercase());
    result.push_str(&value[index + character.len_utf8()..]);

    result
}

/// Classifies an unsuccessful HTTP response without reading its body.
///
/// HTML error pages and other response content are deliberately excluded
/// from error descriptions.
fn classify_http_error(
    status: reqwest::StatusCode,
    retry_after: Option<&reqwest::header::HeaderValue>,
) -> EventSourceError {
    let retry_after = retry_after
        .and_then(|value| value.to_str().ok())
        .map(|value| format!("; retry after {value}"))
        .unwrap_or_default();

    let source: Box<dyn std::error::Error + Send + Sync> = Box::new(io::Error::other(format!(
        "HTTP request failed with status {status}{retry_after}"
    )));

    match status {
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
            EventSourceError::AccessDenied(Some(source))
        }

        reqwest::StatusCode::REQUEST_TIMEOUT | reqwest::StatusCode::TOO_MANY_REQUESTS => {
            EventSourceError::Unavailable(Some(source))
        }

        _ if status.is_server_error() => EventSourceError::Unavailable(Some(source)),

        _ => EventSourceError::InternalError(source),
    }
}

/// Represents a SPARQL JSON response.
#[derive(Debug, Deserialize)]
struct SparqlResponse {
    /// Query results.
    results: SparqlResults,
}

/// Contains the bindings returned by a SPARQL query.
#[derive(Debug, Deserialize)]
struct SparqlResults {
    /// Individual query result rows.
    bindings: Vec<SparqlBinding>,
}

/// Represents a single event binding.
#[derive(Debug, Deserialize)]
struct SparqlBinding {
    /// Event label in the configured language.
    #[serde(rename = "eventLabel")]
    event_label: Option<SparqlValue>,

    /// Event description in the configured language.
    #[serde(rename = "eventDescription")]
    event_description: Option<SparqlValue>,

    /// Event date.
    date: Option<SparqlValue>,

    /// Wikipedia article URL.
    article: Option<SparqlValue>,

    /// Wikipedia article title.
    #[serde(rename = "articleTitle")]
    article_title: Option<SparqlValue>,
}

/// Represents a single SPARQL binding value.
#[derive(Debug, Deserialize)]
struct SparqlValue {
    /// Literal or resource value.
    value: String,
}

/// Represents a Wikipedia MediaWiki API response.
#[derive(Debug, Deserialize)]
struct WikipediaResponse {
    /// Query results, if the request succeeded.
    query: Option<WikipediaQuery>,

    /// API-level error, if present.
    error: Option<WikipediaApiError>,
}

/// Contains Wikipedia page data and title mappings.
#[derive(Debug, Deserialize)]
struct WikipediaQuery {
    /// Normalized page titles.
    #[serde(default)]
    normalized: Vec<WikipediaTitleMapping>,

    /// Redirect mappings.
    #[serde(default)]
    redirects: Vec<WikipediaTitleMapping>,

    /// Retrieved pages.
    #[serde(default)]
    pages: Vec<WikipediaPage>,
}

/// Represents a Wikipedia title mapping.
#[derive(Debug, Deserialize)]
struct WikipediaTitleMapping {
    /// Original title.
    from: String,

    /// Resolved title.
    to: String,
}

/// Represents a Wikipedia article returned by the API.
#[derive(Debug, Deserialize)]
struct WikipediaPage {
    /// Normalized article title.
    title: String,

    /// Extracted plain-text article introduction.
    extract: Option<String>,
}

/// Represents an error returned by the Wikipedia API.
#[derive(Debug, Deserialize)]
struct WikipediaApiError {
    /// Error identifier.
    /// Error identifier.
    code: String,

    /// Human-readable error information.
    info: Option<String>,
}

/// Represents an HTTP error returned by Wikidata Query Service.
#[derive(Debug, Deserialize)]
struct WikidataHttpError {
    /// Error category.
    #[serde(rename = "errorType")]
    error_type: Option<String>,

    /// Human-readable error description.
    message: Option<String>,
}
