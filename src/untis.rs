use chrono::NaiveDate;
use reqwest::{Client, StatusCode, Url};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    error::Error,
    fmt,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_ATTEMPTS: usize = 3;
const DEFAULT_CACHE_TTL_SECS: u64 = 60;

fn log_info(message: &str) {
    eprintln!("[webuntis-timetable-mcp] {message}");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Config,
    Input,
    Auth,
    Network,
    Upstream,
    Data,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Config => "CONFIG",
            Self::Input => "INPUT",
            Self::Auth => "AUTH",
            Self::Network => "NETWORK",
            Self::Upstream => "UPSTREAM",
            Self::Data => "DATA",
        }
    }
}

#[derive(Clone, Debug)]
pub struct UntisError {
    pub kind: ErrorKind,
    pub message: String,
}

impl UntisError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn config(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Config, message)
    }

    pub fn input(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Input, message)
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Auth, message)
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network, message)
    }

    pub fn upstream(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Upstream, message)
    }

    pub fn data(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Data, message)
    }

    fn from_reqwest(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::network("request to WebUntis timed out")
        } else if error.is_connect() {
            Self::network(format!("could not connect to WebUntis: {error}"))
        } else if error.is_decode() {
            Self::data(format!("WebUntis returned an unreadable response: {error}"))
        } else if matches!(
            error.status(),
            Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
        ) {
            Self::auth(
                "WebUntis rejected authentication; check the configured credentials and school",
            )
        } else {
            Self::upstream(format!("WebUntis request failed: {error}"))
        }
    }
}

impl fmt::Display for UntisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.kind.code(), self.message)
    }
}

impl Error for UntisError {}

pub type UntisResult<T> = Result<T, UntisError>;

#[derive(Clone, Debug)]
pub(crate) struct ProfileConfig {
    name: String,
    server_base: String,
    school: String,
    username: String,
    password: String,
    user_agent: String,
    cache_ttl: Duration,
}

const FIELD_SUFFIXES: [(&str, &str); 6] = [
    ("CACHE_TTL_SECS", "cache_ttl"),
    ("SERVER_BASE", "server_base"),
    ("USERAGENT", "user_agent"),
    ("PASSWORD", "password"),
    ("SCHOOL", "school"),
    ("USER", "username"),
];

fn usable_value(value: Option<String>) -> Option<String> {
    value.filter(|value| {
        let value = value.trim();
        !value.is_empty() && !(value.contains('<') && value.contains('>'))
    })
}

fn parse_profiles<I>(vars: I) -> UntisResult<BTreeMap<String, ProfileConfig>>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut raw: BTreeMap<String, HashMap<&'static str, String>> = BTreeMap::new();
    for (key, value) in vars {
        let Some(rest) = key.strip_prefix("WEBUNTIS_") else {
            continue;
        };
        for (suffix, field) in FIELD_SUFFIXES {
            let profile = if rest == suffix {
                Some("default".to_owned())
            } else if let Some(prefix) = rest.strip_suffix(&format!("_{suffix}")) {
                if prefix.is_empty()
                    || !prefix
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    continue;
                }
                Some(prefix.to_lowercase())
            } else {
                None
            };
            if let Some(profile) = profile {
                raw.entry(profile).or_default().insert(field, value);
                break;
            }
        }
    }

    if raw.is_empty() {
        return Err(UntisError::config(
            "No WebUntis profile is configured. Set WEBUNTIS_SERVER_BASE, WEBUNTIS_SCHOOL, WEBUNTIS_USER and WEBUNTIS_PASSWORD in your .env file (see .env.example).",
        ));
    }

    let mut profiles = BTreeMap::new();
    for (name, fields) in raw {
        let get = |field: &str| fields.get(field).cloned();
        let server_base = usable_value(get("server_base")).ok_or_else(|| {
            UntisError::config(format!(
                "Profile '{name}': WEBUNTIS_SERVER_BASE is missing or still a placeholder. Copy it from your browser's WebUntis address (see README: \"Finding your WebUntis settings\")."
            ))
        })?;
        validate_server_base(&server_base, &name)?;
        let school = usable_value(get("school")).ok_or_else(|| {
            UntisError::config(format!(
                "Profile '{name}': WEBUNTIS_SCHOOL is missing or still a placeholder. Copy the school value from your WebUntis login URL (see README)."
            ))
        })?;
        if school
            .chars()
            .any(|c| c.is_whitespace() || c == '/' || c == '\\')
        {
            return Err(UntisError::config(format!(
                "Profile '{name}': WEBUNTIS_SCHOOL must be the bare school identifier from the login URL, without spaces or slashes."
            )));
        }
        let username = usable_value(get("username")).ok_or_else(|| {
            UntisError::config(format!(
                "Profile '{name}': WEBUNTIS_USER is missing or still a placeholder."
            ))
        })?;
        let password = get("password")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                UntisError::config(format!(
                    "Profile '{name}': WEBUNTIS_PASSWORD is missing or still a placeholder."
                ))
            })?;
        let user_agent =
            usable_value(get("user_agent")).unwrap_or_else(|| "Mozilla/5.0".to_owned());
        let cache_ttl = match usable_value(get("cache_ttl")) {
            None => Duration::from_secs(DEFAULT_CACHE_TTL_SECS),
            Some(value) => match value.parse::<u64>() {
                Ok(secs) => Duration::from_secs(secs),
                Err(_) => {
                    return Err(UntisError::config(format!(
                        "Profile '{name}': WEBUNTIS_CACHE_TTL_SECS must be a non-negative integer number of seconds."
                    )));
                }
            },
        };
        profiles.insert(
            name.clone(),
            ProfileConfig {
                name,
                server_base,
                school,
                username,
                password,
                user_agent,
                cache_ttl,
            },
        );
    }
    Ok(profiles)
}

fn validate_server_base(server_base: &str, profile: &str) -> UntisResult<()> {
    let normalized = format!("{}/", server_base.trim_end_matches('/'));
    let url = Url::parse(&normalized).map_err(|_| {
        UntisError::config(format!(
            "Profile '{profile}': WEBUNTIS_SERVER_BASE is not a valid URL. Expected something like https://<school>.webuntis.com/WebUntis (see README)."
        ))
    })?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(UntisError::config(format!(
            "Profile '{profile}': WEBUNTIS_SERVER_BASE must be an http(s) URL including the host, e.g. https://<school>.webuntis.com/WebUntis."
        )));
    }
    Ok(())
}

#[derive(Clone)]
struct CacheEntry {
    fetched_at: Instant,
    result: TimetableResult,
}

#[derive(Clone)]
struct ProfileClient {
    config: ProfileConfig,
    http: Client,
    token: Arc<tokio::sync::Mutex<Option<String>>>,
    cache: Arc<Mutex<HashMap<(NaiveDate, NaiveDate), CacheEntry>>>,
}

impl ProfileClient {
    fn new(config: ProfileConfig) -> UntisResult<Self> {
        let http = Client::builder()
            .cookie_store(true)
            .user_agent(config.user_agent.clone())
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| UntisError::config(format!("could not build HTTP client: {error}")))?;
        Ok(Self {
            config,
            http,
            token: Arc::new(tokio::sync::Mutex::new(None)),
            cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    fn base_url(&self) -> UntisResult<Url> {
        let normalized = format!("{}/", self.config.server_base.trim_end_matches('/'));
        Url::parse(&normalized)
            .map_err(|_| UntisError::config("WEBUNTIS_SERVER_BASE is not a valid URL"))
    }

    async fn cached_token(&self) -> UntisResult<String> {
        let mut guard = self.token.lock().await;
        if let Some(token) = guard.clone() {
            return Ok(token);
        }
        let token = self.login().await?;
        *guard = Some(token.clone());
        Ok(token)
    }

    async fn clear_token(&self) {
        *self.token.lock().await = None;
    }

    async fn login(&self) -> UntisResult<String> {
        let base = self.base_url()?;
        let index_resp = send_with_retry(
            self.http
                .get(
                    base.join("index.do")
                        .map_err(|error| UntisError::data(error.to_string()))?,
                )
                .query(&[("school", self.config.school.as_str())]),
        )
        .await?;
        ensure_success(index_resp, "login page").await?;

        let login_resp = send_with_retry(
            self.http
                .post(
                    base.join("j_spring_security_check")
                        .map_err(|error| UntisError::data(error.to_string()))?,
                )
                .form(&[
                    ("school", self.config.school.as_str()),
                    ("j_username", self.config.username.as_str()),
                    ("j_password", self.config.password.as_str()),
                ]),
        )
        .await?;
        ensure_success(login_resp, "login").await?;

        let token_resp = send_with_retry(
            self.http.get(
                base.join("api/token/new")
                    .map_err(|error| UntisError::data(error.to_string()))?,
            ),
        )
        .await?;
        let token_resp = ensure_success(token_resp, "token request").await?;
        let token_text = token_resp
            .text()
            .await
            .map_err(|error| UntisError::from_reqwest(&error))?;
        let token: String = serde_json::from_str(&token_text)
            .unwrap_or_else(|_| token_text.trim().trim_matches('"').to_owned());
        if token.is_empty() {
            return Err(UntisError::auth(
                "WebUntis returned an empty authentication token; check WEBUNTIS_USER, WEBUNTIS_PASSWORD and WEBUNTIS_SCHOOL",
            ));
        }
        log_info(&format!("profile '{}': login succeeded", self.config.name));
        Ok(token)
    }

    async fn fetch_filter(
        &self,
        token: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<String> {
        let base = self.base_url()?;
        let start_text = start.format("%Y-%m-%d").to_string();
        let end_text = end.format("%Y-%m-%d").to_string();
        let resp = send_with_retry(
            self.http
                .get(
                    base.join("api/rest/view/v1/timetable/filter")
                        .map_err(|error| UntisError::data(error.to_string()))?,
                )
                .bearer_auth(token)
                .query(&[
                    ("resourceType", "STUDENT"),
                    ("timetableType", "MY_TIMETABLE"),
                    ("start", start_text.as_str()),
                    ("end", end_text.as_str()),
                ]),
        )
        .await?;
        let filter = read_json(resp, "timetable filter").await?;
        let id_value = filter.pointer("/preSelected/id").ok_or_else(|| {
            UntisError::data("Could not determine the logged-in WebUntis student's id")
        })?;
        match id_value {
            Value::String(value) => Ok(value.clone()),
            Value::Number(value) => Ok(value.to_string()),
            _ => Err(UntisError::data(
                "Could not determine the logged-in WebUntis student's id",
            )),
        }
    }

    async fn fetch_entries_once(
        &self,
        token: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<TimetableResult> {
        let resource_id = self.fetch_filter(token, start, end).await?;
        let base = self.base_url()?;
        let start_text = start.format("%Y-%m-%d").to_string();
        let end_text = end.format("%Y-%m-%d").to_string();
        let resp = send_with_retry(
            self.http
                .get(
                    base.join("api/rest/view/v1/timetable/entries")
                        .map_err(|error| UntisError::data(error.to_string()))?,
                )
                .bearer_auth(token)
                .query(&[
                    ("start", start_text.as_str()),
                    ("end", end_text.as_str()),
                    ("format", "1"),
                    ("resourceType", "STUDENT"),
                    ("resources", resource_id.as_str()),
                    ("periodTypes", ""),
                    ("timetableType", "MY_TIMETABLE"),
                    ("layout", "START_TIME"),
                ]),
        )
        .await?;
        let data = read_json(resp, "timetable entries").await?;
        let (lessons, skipped_entries) = parse_lessons(&data)?;
        Ok(TimetableResult {
            start: start_text,
            end: end_text,
            lessons,
            skipped_entries,
        })
    }

    async fn fetch_chunk(&self, start: NaiveDate, end: NaiveDate) -> UntisResult<TimetableResult> {
        let token = self.cached_token().await?;
        match self.fetch_entries_once(&token, start, end).await {
            Ok(result) => Ok(result),
            Err(error) if error.kind == ErrorKind::Auth => {
                log_info(&format!(
                    "profile '{}': authentication rejected, logging in again",
                    self.config.name
                ));
                self.clear_token().await;
                let fresh = self.cached_token().await?;
                self.fetch_entries_once(&fresh, start, end).await
            }
            Err(error) => Err(error),
        }
    }

    async fn fetch_rest_json(&self, path: &str, params: &[(&str, String)]) -> UntisResult<Value> {
        let base = self.base_url()?;
        let url = base
            .join(path.trim_start_matches('/'))
            .map_err(|error| UntisError::data(error.to_string()))?;
        for attempt in 0..2 {
            let token = if attempt == 0 {
                self.cached_token().await?
            } else {
                self.clear_token().await;
                self.cached_token().await?
            };
            let resp =
                send_with_retry(self.http.get(url.clone()).bearer_auth(&token).query(params))
                    .await?;
            if matches!(
                resp.status(),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
            ) && attempt == 0
            {
                continue;
            }
            return read_json(resp, path).await.map_err(|error| {
                if error.kind == ErrorKind::Auth {
                    UntisError::auth(format!(
                        "{path}: WebUntis denied access (HTTP 403) even after re-login; your account may lack permission for this feature or your school may not have enabled it"
                    ))
                } else {
                    error
                }
            });
        }
        unreachable!("auth retry loop returns on the second attempt")
    }

    async fn fetch_timetable_range(
        &self,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<TimetableResult> {
        if !self.config.cache_ttl.is_zero()
            && let Some(entry) = self
                .cache
                .lock()
                .expect("cache lock")
                .get(&(start, end))
                .filter(|entry| entry.fetched_at.elapsed() < self.config.cache_ttl)
        {
            log_info(&format!(
                "profile '{}': timetable cache hit for {start}..{end}",
                self.config.name
            ));
            return Ok(entry.result.clone());
        }

        let mut lessons = Vec::new();
        let mut skipped_entries = 0;
        for (chunk_start, chunk_end) in chunk_ranges(start, end) {
            let chunk = self.fetch_chunk(chunk_start, chunk_end).await?;
            lessons.extend(chunk.lessons);
            skipped_entries += chunk.skipped_entries;
        }
        lessons.sort_by(|a, b| {
            (&a.date, &a.start_time, &a.end_time, a.id).cmp(&(
                &b.date,
                &b.start_time,
                &b.end_time,
                b.id,
            ))
        });
        let result = TimetableResult {
            start: start.format("%Y-%m-%d").to_string(),
            end: end.format("%Y-%m-%d").to_string(),
            lessons,
            skipped_entries,
        };
        if !self.config.cache_ttl.is_zero() {
            self.cache.lock().expect("cache lock").insert(
                (start, end),
                CacheEntry {
                    fetched_at: Instant::now(),
                    result: result.clone(),
                },
            );
        }
        Ok(result)
    }
}

#[derive(Clone)]
pub struct UntisClient {
    profiles: Arc<HashMap<String, ProfileClient>>,
    profile_names: Arc<Vec<String>>,
    default_profile: String,
}

impl UntisClient {
    pub fn from_env() -> Result<Self, Box<dyn Error>> {
        let configs = parse_profiles(std::env::vars())?;
        Ok(Self::from_configs(configs)?)
    }

    pub(crate) fn from_configs(configs: BTreeMap<String, ProfileConfig>) -> UntisResult<Self> {
        let profile_names: Vec<String> = configs.keys().cloned().collect();
        let default_profile = if configs.contains_key("default") {
            "default".to_owned()
        } else {
            profile_names.first().cloned().unwrap_or_default()
        };
        let mut profiles = HashMap::new();
        for (name, config) in &configs {
            profiles.insert(name.clone(), ProfileClient::new(config.clone())?);
        }
        log_info(&format!(
            "loaded {} profile(s): {}; default: {}",
            profile_names.len(),
            profile_names.join(", "),
            default_profile
        ));
        Ok(Self {
            profiles: Arc::new(profiles),
            profile_names: Arc::new(profile_names),
            default_profile,
        })
    }

    pub fn profile_names(&self) -> &[String] {
        &self.profile_names
    }

    fn profile(&self, account: Option<&str>) -> UntisResult<&ProfileClient> {
        let wanted = account
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_lowercase)
            .unwrap_or_else(|| self.default_profile.clone());
        self.profiles.get(&wanted).ok_or_else(|| {
            UntisError::input(format!(
                "unknown account/profile '{wanted}'; configured profiles: {}",
                self.profile_names.join(", ")
            ))
        })
    }

    pub async fn fetch_timetable(
        &self,
        account: Option<&str>,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<TimetableResult> {
        if end < start {
            return Err(UntisError::input("end must be on or after start"));
        }
        self.profile(account)?
            .fetch_timetable_range(start, end)
            .await
    }

    pub async fn fetch_substitutions(
        &self,
        account: Option<&str>,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<SubstitutionResult> {
        let timetable = self.fetch_timetable(account, start, end).await?;
        Ok(SubstitutionResult {
            start: timetable.start.clone(),
            end: timetable.end.clone(),
            lessons: timetable
                .lessons
                .into_iter()
                .filter(|lesson| {
                    lesson.is_cancelled || lesson.is_substitution || lesson.is_room_change
                })
                .collect(),
            skipped_entries: timetable.skipped_entries,
        })
    }

    pub async fn fetch_homework(
        &self,
        account: Option<&str>,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<ItemsResult> {
        let profile = self.profile(account)?;
        let params = date_params(start, end);
        let data = profile
            .fetch_rest_json("api/homeworks/lessons", &params)
            .await?;
        Ok(ItemsResult {
            start: start.format("%Y-%m-%d").to_string(),
            end: end.format("%Y-%m-%d").to_string(),
            items: extract_items(
                &data,
                &["homeworks", "homeWorks", "lessons", "items", "data"],
            ),
        })
    }

    pub async fn fetch_exams(
        &self,
        account: Option<&str>,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<ItemsResult> {
        let profile = self.profile(account)?;
        let params = date_params(start, end);
        let data = profile.fetch_rest_json("api/exams", &params).await?;
        Ok(ItemsResult {
            start: start.format("%Y-%m-%d").to_string(),
            end: end.format("%Y-%m-%d").to_string(),
            items: extract_items(&data, &["exams", "items", "data"]),
        })
    }

    pub async fn fetch_absences(
        &self,
        account: Option<&str>,
        start: NaiveDate,
        end: NaiveDate,
    ) -> UntisResult<AbsencesResult> {
        let profile = self.profile(account)?;
        let token = profile.cached_token().await?;
        let student_id = match profile.fetch_filter(&token, start, end).await {
            Ok(id) => id,
            Err(error) if error.kind == ErrorKind::Auth => {
                profile.clear_token().await;
                let fresh = profile.cached_token().await?;
                profile.fetch_filter(&fresh, start, end).await?
            }
            Err(error) => return Err(error),
        };
        let mut params = date_params(start, end);
        params.push(("studentId", student_id));
        params.push(("excuseStatusId", "-1".to_owned()));
        let data = profile
            .fetch_rest_json("api/classreg/absences/students", &params)
            .await?;
        let items = extract_items(&data, &["absences", "items", "data"]);
        let mut absences = Vec::new();
        let mut skipped_entries = 0;
        for item in &items {
            match parse_absence(item) {
                Some(absence) => absences.push(absence),
                None => skipped_entries += 1,
            }
        }
        absences.sort_by(|a, b| {
            (&b.start_date, &b.start_time, b.id).cmp(&(&a.start_date, &a.start_time, a.id))
        });
        Ok(AbsencesResult {
            start: start.format("%Y-%m-%d").to_string(),
            end: end.format("%Y-%m-%d").to_string(),
            absences,
            skipped_entries,
        })
    }

    pub async fn fetch_messages(&self, account: Option<&str>) -> UntisResult<MessagesResult> {
        let profile = self.profile(account)?;
        let data = profile
            .fetch_rest_json("api/rest/view/v1/messages", &[])
            .await?;
        Ok(MessagesResult {
            items: extract_items(&data, &["messages", "items", "data"]),
        })
    }
}

fn date_params(start: NaiveDate, end: NaiveDate) -> Vec<(&'static str, String)> {
    vec![
        ("startDate", start.format("%Y%m%d").to_string()),
        ("endDate", end.format("%Y%m%d").to_string()),
    ]
}

fn is_retryable_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::REQUEST_TIMEOUT
            | StatusCode::TOO_MANY_REQUESTS
            | StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    )
}

async fn send_with_retry(mut request: reqwest::RequestBuilder) -> UntisResult<reqwest::Response> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let retry_request = if attempt < MAX_ATTEMPTS {
            request.try_clone()
        } else {
            None
        };
        match request.send().await {
            Ok(response) => {
                if is_retryable_status(response.status()) && attempt < MAX_ATTEMPTS {
                    log_info(&format!(
                        "transient HTTP {} (attempt {attempt}/{MAX_ATTEMPTS}), retrying",
                        response.status()
                    ));
                    request = retry_request.expect("retry clone available before last attempt");
                    tokio::time::sleep(Duration::from_millis(200 * (1 << (attempt - 1)))).await;
                    continue;
                }
                return Ok(response);
            }
            Err(error) => {
                let retryable = error.is_timeout() || error.is_connect();
                if retryable && attempt < MAX_ATTEMPTS {
                    log_info(&format!(
                        "transient network error (attempt {attempt}/{MAX_ATTEMPTS}), retrying"
                    ));
                    request = retry_request.expect("retry clone available before last attempt");
                    tokio::time::sleep(Duration::from_millis(200 * (1 << (attempt - 1)))).await;
                    continue;
                }
                return Err(UntisError::from_reqwest(&error));
            }
        }
    }
}

async fn ensure_success(
    response: reqwest::Response,
    context: &str,
) -> UntisResult<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        Err(UntisError::auth(format!(
            "{context}: WebUntis rejected authentication (HTTP {status}); check WEBUNTIS_USER, WEBUNTIS_PASSWORD and WEBUNTIS_SCHOOL"
        )))
    } else {
        Err(UntisError::upstream(format!(
            "{context}: WebUntis returned HTTP {status}"
        )))
    }
}

async fn read_json(response: reqwest::Response, context: &str) -> UntisResult<Value> {
    let response = ensure_success(response, context).await?;
    response
        .json()
        .await
        .map_err(|error| UntisError::from_reqwest(&error))
}

pub fn chunk_ranges(start: NaiveDate, end: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
    let mut ranges = Vec::new();
    let mut chunk_start = start;
    while chunk_start <= end {
        let chunk_end = std::cmp::min(chunk_start + chrono::Duration::days(62), end);
        ranges.push((chunk_start, chunk_end));
        chunk_start = chunk_end + chrono::Duration::days(1);
    }
    ranges
}

fn extract_items(value: &Value, keys: &[&str]) -> Vec<Value> {
    match value {
        Value::Array(items) => items.clone(),
        Value::Object(_) => {
            for key in keys {
                if let Some(inner) = value.get(*key) {
                    match inner {
                        Value::Array(items) => return items.clone(),
                        Value::Object(_) => {
                            let nested = extract_items(inner, keys);
                            if !nested.is_empty() {
                                return nested;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct ElementInfo {
    pub id: i64,
    pub name: String,
    pub long_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct LessonPeriod {
    pub id: i64,
    pub date: String,
    pub start_time: String,
    pub end_time: String,
    pub subjects: Vec<ElementInfo>,
    pub original_subjects: Vec<ElementInfo>,
    pub teachers: Vec<ElementInfo>,
    pub original_teachers: Vec<ElementInfo>,
    pub rooms: Vec<ElementInfo>,
    pub original_rooms: Vec<ElementInfo>,
    pub klassen: Vec<ElementInfo>,
    pub original_klassen: Vec<ElementInfo>,
    pub code: Option<String>,
    #[serde(rename = "type")]
    pub lesson_type: String,
    pub is_cancelled: bool,
    pub is_substitution: bool,
    pub is_room_change: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct TimetableResult {
    pub start: String,
    pub end: String,
    pub lessons: Vec<LessonPeriod>,
    pub skipped_entries: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct SubstitutionResult {
    pub start: String,
    pub end: String,
    pub lessons: Vec<LessonPeriod>,
    pub skipped_entries: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct ItemsResult {
    pub start: String,
    pub end: String,
    pub items: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct MessagesResult {
    pub items: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct Absence {
    pub id: i64,
    pub student_name: String,
    pub start_date: String,
    pub end_date: String,
    pub start_time: String,
    pub end_time: String,
    pub reason: String,
    pub text: String,
    pub excuse_status: String,
    pub is_excused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct AbsencesResult {
    pub start: String,
    pub end: String,
    pub absences: Vec<Absence>,
    pub skipped_entries: usize,
}

#[derive(Clone, Copy)]
enum ElementKind {
    Teacher,
    Subject,
    Room,
    Class,
}

impl ElementKind {
    fn from_api(value: &str) -> Option<Self> {
        match value {
            "TEACHER" => Some(Self::Teacher),
            "SUBJECT" => Some(Self::Subject),
            "ROOM" => Some(Self::Room),
            "CLASS" => Some(Self::Class),
            _ => None,
        }
    }
}

#[derive(Default)]
struct LessonElements {
    teachers: Vec<ElementInfo>,
    original_teachers: Vec<ElementInfo>,
    subjects: Vec<ElementInfo>,
    original_subjects: Vec<ElementInfo>,
    rooms: Vec<ElementInfo>,
    original_rooms: Vec<ElementInfo>,
    klassen: Vec<ElementInfo>,
    original_klassen: Vec<ElementInfo>,
}

impl LessonElements {
    fn add(&mut self, kind: ElementKind, element: ElementInfo, original: bool) {
        let target = match (kind, original) {
            (ElementKind::Teacher, false) => &mut self.teachers,
            (ElementKind::Teacher, true) => &mut self.original_teachers,
            (ElementKind::Subject, false) => &mut self.subjects,
            (ElementKind::Subject, true) => &mut self.original_subjects,
            (ElementKind::Room, false) => &mut self.rooms,
            (ElementKind::Room, true) => &mut self.original_rooms,
            (ElementKind::Class, false) => &mut self.klassen,
            (ElementKind::Class, true) => &mut self.original_klassen,
        };
        target.push(element);
    }
}

fn parse_lessons(data: &Value) -> UntisResult<(Vec<LessonPeriod>, usize)> {
    let days = data
        .get("days")
        .and_then(Value::as_array)
        .ok_or_else(|| UntisError::data("WebUntis timetable response is missing its days array"))?;

    let mut lessons = Vec::new();
    let mut skipped_entries = 0;
    for day in days {
        let entries = day.get("gridEntries").and_then(Value::as_array);
        let Some(date) = string_value(day.get("date")) else {
            skipped_entries += entries.map_or(1, Vec::len);
            continue;
        };
        let Some(entries) = entries else {
            skipped_entries += 1;
            continue;
        };
        for entry in entries {
            match parse_lesson(entry, &date) {
                Some(lesson) => lessons.push(lesson),
                None => skipped_entries += 1,
            }
        }
    }
    Ok((lessons, skipped_entries))
}

fn parse_lesson(entry: &Value, date: &str) -> Option<LessonPeriod> {
    let start_time = time_part(entry.pointer("/duration/start"))?;
    let end_time = time_part(entry.pointer("/duration/end"))?;

    let mut elements = LessonElements::default();
    let mut positions: Vec<(usize, String)> = entry
        .as_object()?
        .keys()
        .filter_map(|key| {
            let suffix = key.strip_prefix("position")?;
            let number: usize = suffix.parse().ok()?;
            Some((number, key.clone()))
        })
        .collect();
    positions.sort();
    for (_, key) in positions {
        let Some(items) = entry.get(&key).and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            for (field, original) in [("current", false), ("removed", true)] {
                if let Some(value) = item.get(field)
                    && let Some(kind) = value
                        .get("type")
                        .and_then(Value::as_str)
                        .and_then(ElementKind::from_api)
                {
                    elements.add(kind, parse_element(value), original);
                }
            }
        }
    }

    let status = string_value(entry.get("status"))
        .unwrap_or_else(|| "REGULAR".to_owned())
        .to_ascii_uppercase();
    let id = entry
        .get("ids")
        .and_then(Value::as_array)
        .and_then(|ids| ids.first())
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| string_value(Some(value))?.parse().ok())
        })
        .unwrap_or(0);
    let mut notes: Vec<String> = Vec::new();
    for key in ["lessonInfo", "substitutionText", "notesAll"] {
        if let Some(text) = entry.get(key).and_then(Value::as_str) {
            let text = text.trim();
            if !text.is_empty() && !notes.iter().any(|note| note == text) {
                notes.push(text.to_owned());
            }
        }
    }
    let code = string_value(entry.get("code"))
        .filter(|value| !value.trim().is_empty())
        .or_else(|| (status != "REGULAR").then(|| status.clone()));

    Some(LessonPeriod {
        id,
        date: date.to_owned(),
        start_time,
        end_time,
        is_cancelled: status == "CANCELLED",
        is_substitution: !elements.original_teachers.is_empty()
            || !elements.original_subjects.is_empty(),
        is_room_change: !elements.original_rooms.is_empty(),
        subjects: elements.subjects,
        original_subjects: elements.original_subjects,
        teachers: elements.teachers,
        original_teachers: elements.original_teachers,
        rooms: elements.rooms,
        original_rooms: elements.original_rooms,
        klassen: elements.klassen,
        original_klassen: elements.original_klassen,
        code,
        lesson_type: string_value(entry.get("type")).unwrap_or_else(|| "ls".to_owned()),
        notes,
    })
}

fn parse_element(value: &Value) -> ElementInfo {
    ElementInfo {
        id: value.get("id").and_then(Value::as_i64).unwrap_or(0),
        name: string_value(value.get("shortName")).unwrap_or_default(),
        long_name: string_value(value.get("longName")).unwrap_or_default(),
    }
}

fn parse_absence(item: &Value) -> Option<Absence> {
    let start_date = first_date(item, &["startDate", "start_date", "startDateTime"])?;
    let end_date = first_date(item, &["endDate", "end_date", "endDateTime"])?;
    let start_time = first_time(item, &["startTime", "start_time"], &["startDateTime"]);
    let end_time = first_time(item, &["endTime", "end_time"], &["endDateTime"]);
    let is_excused = bool_value(item, &["isExcused", "excused"]);
    let excuse_status = excuse_status(item, is_excused);
    Some(Absence {
        id: int_value(item, &["id"]),
        student_name: text_value(item, &["studentName", "student_name", "student"]),
        start_date,
        end_date,
        start_time,
        end_time,
        reason: text_value(item, &["reason", "absenceReason", "reasonText"]),
        text: text_value(item, &["text", "note", "comment"]),
        excuse_status,
        is_excused,
    })
}

fn excuse_status(item: &Value, is_excused: bool) -> String {
    if let Some(status) = text_value_nonempty(item, &["excuseStatus", "excuse_status"]) {
        return status;
    }
    if let Some(excuse) = item.get("excuse").filter(|value| !value.is_null()) {
        if let Some(text) = excuse
            .get("text")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
        {
            return text.to_owned();
        }
        return "excused".to_owned();
    }
    if is_excused {
        "excused".to_owned()
    } else {
        "not excused".to_owned()
    }
}

fn first_date(item: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| untis_date_to_iso(item.get(*key)?))
}

fn first_time(item: &Value, keys: &[&str], datetime_keys: &[&str]) -> String {
    for key in keys {
        if let Some(time) = item.get(*key).and_then(untis_time_to_string) {
            return time;
        }
    }
    for key in datetime_keys {
        if let Some(value) = item.get(*key).and_then(Value::as_str)
            && let Some((_, time)) = value.split_once('T')
            && !time.is_empty()
        {
            return time.to_owned();
        }
    }
    String::new()
}

fn untis_date_to_iso(value: &Value) -> Option<String> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => return None,
    };
    let digits: String = text.chars().take(10).collect();
    let parsed = if digits.len() == 8 && digits.chars().all(|c| c.is_ascii_digit()) {
        NaiveDate::parse_from_str(&digits, "%Y%m%d").ok()
    } else {
        NaiveDate::parse_from_str(&digits, "%Y-%m-%d").ok()
    }?;
    Some(parsed.format("%Y-%m-%d").to_string())
}

fn untis_time_to_string(value: &Value) -> Option<String> {
    match value {
        Value::Number(number) => {
            let raw = number.as_i64()?;
            if raw == 0 {
                return Some(String::new());
            }
            Some(format!("{:02}:{:02}", raw / 100, raw % 100))
        }
        Value::String(text) => {
            let text = text.trim();
            if text.is_empty() {
                return Some(String::new());
            }
            if let Some((_, time)) = text.split_once('T') {
                return Some(time.to_owned());
            }
            if text.contains(':') {
                return Some(text.to_owned());
            }
            let raw: i64 = text.parse().ok()?;
            Some(format!("{:02}:{:02}", raw / 100, raw % 100))
        }
        _ => None,
    }
}

fn int_value(item: &Value, keys: &[&str]) -> i64 {
    for key in keys {
        if let Some(value) = item.get(*key) {
            if let Some(number) = value.as_i64() {
                return number;
            }
            if let Some(text) = value.as_str()
                && let Ok(number) = text.parse()
            {
                return number;
            }
        }
    }
    0
}

fn bool_value(item: &Value, keys: &[&str]) -> bool {
    keys.iter()
        .find_map(|key| item.get(*key).and_then(Value::as_bool))
        .unwrap_or(false)
}

fn text_value_nonempty(item: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        let value = item.get(*key)?;
        match value {
            Value::String(text) if !text.is_empty() => Some(text.clone()),
            Value::Object(_) => value
                .get("text")
                .or_else(|| value.get("name"))
                .or_else(|| value.get("longName"))
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned),
            _ => None,
        }
    })
}

fn text_value(item: &Value, keys: &[&str]) -> String {
    text_value_nonempty(item, keys).unwrap_or_default()
}

fn string_value(value: Option<&Value>) -> Option<String> {
    value.and_then(|value| match value {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    })
}

fn time_part(value: Option<&Value>) -> Option<String> {
    string_value(value)
        .map(|value| value.rsplit('T').next().unwrap_or_default().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn var_pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn valid_vars() -> Vec<(String, String)> {
        var_pairs(&[
            (
                "WEBUNTIS_SERVER_BASE",
                "https://school.example.com/WebUntis",
            ),
            ("WEBUNTIS_SCHOOL", "example"),
            ("WEBUNTIS_USER", "student"),
            ("WEBUNTIS_PASSWORD", "secret"),
        ])
    }

    #[test]
    fn parses_lesson_fields_and_original_elements() {
        let data = json!({
            "days": [{
                "date": "2026-12-08",
                "gridEntries": [{
                    "ids": [21],
                    "duration": {"start": "2026-12-08T08:00", "end": "2026-12-08T08:45"},
                    "status": "CHANGED",
                    "type": "ls",
                    "lessonInfo": "Room changed",
                    "position1": [{
                        "current": {"id": 2, "type": "SUBJECT", "shortName": "M", "longName": "Math"},
                        "removed": null
                    }],
                    "position2": [{
                        "current": {"id": 3, "type": "ROOM", "shortName": "R2", "longName": "Room 2"},
                        "removed": {"id": 4, "type": "ROOM", "shortName": "R1", "longName": "Room 1"}
                    }]
                }]
            }]
        });

        let (lessons, skipped) = parse_lessons(&data).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(lessons.len(), 1);
        let lesson = &lessons[0];
        assert_eq!(lesson.id, 21);
        assert_eq!(lesson.date, "2026-12-08");
        assert_eq!(lesson.start_time, "08:00");
        assert_eq!(lesson.subjects[0].name, "M");
        assert_eq!(lesson.original_rooms[0].name, "R1");
        assert!(!lesson.is_substitution);
        assert!(lesson.is_room_change);
        assert!(!lesson.is_cancelled);
        assert_eq!(lesson.code.as_deref(), Some("CHANGED"));
        assert_eq!(lesson.notes, vec!["Room changed".to_owned()]);
    }

    #[test]
    fn flags_substitution_and_cancellation_from_originals_and_status() {
        let data = json!({
            "days": [{
                "date": "2026-12-08",
                "gridEntries": [
                    {
                        "ids": [1],
                        "duration": {"start": "2026-12-08T08:00", "end": "2026-12-08T08:45"},
                        "status": "CHANGED",
                        "type": "ls",
                        "position2": [{
                            "current": {"id": 9, "type": "TEACHER", "shortName": "NEW", "longName": "New Teacher"},
                            "removed": {"id": 8, "type": "TEACHER", "shortName": "OLD", "longName": "Old Teacher"}
                        }]
                    },
                    {
                        "ids": [2],
                        "duration": {"start": "2026-12-08T09:00", "end": "2026-12-08T09:45"},
                        "status": "CANCELLED",
                        "type": "ls"
                    },
                    {
                        "ids": [3],
                        "duration": {"start": "2026-12-08T10:00", "end": "2026-12-08T10:45"},
                        "type": "ls"
                    }
                ]
            }]
        });

        let (lessons, skipped) = parse_lessons(&data).unwrap();
        assert_eq!(skipped, 0);
        assert!(lessons[0].is_substitution);
        assert_eq!(lessons[0].original_teachers[0].name, "OLD");
        assert!(lessons[1].is_cancelled);
        assert_eq!(lessons[1].code.as_deref(), Some("CANCELLED"));
        assert!(!lessons[2].is_cancelled);
        assert!(!lessons[2].is_substitution);
        assert_eq!(lessons[2].code, None);
    }

    #[test]
    fn reads_positions_beyond_seven_and_collects_deduped_notes() {
        let data = json!({
            "days": [{
                "date": "2026-12-08",
                "gridEntries": [{
                    "ids": [5],
                    "duration": {"start": "2026-12-08T08:00", "end": "2026-12-08T08:45"},
                    "lessonInfo": "Bring calculator",
                    "substitutionText": "Bring calculator",
                    "notesAll": "Exam next week",
                    "position9": [{
                        "current": {"id": 2, "type": "SUBJECT", "shortName": "M", "longName": "Math"},
                        "removed": null
                    }]
                }]
            }]
        });

        let (lessons, _) = parse_lessons(&data).unwrap();
        assert_eq!(lessons[0].subjects[0].name, "M");
        assert_eq!(
            lessons[0].notes,
            vec!["Bring calculator".to_owned(), "Exam next week".to_owned()]
        );
    }

    #[test]
    fn malformed_entries_are_skipped_and_counted() {
        let data = json!({
            "days": [
                {
                    "date": "2026-12-08",
                    "gridEntries": [
                        {
                            "ids": [1],
                            "duration": {"start": "2026-12-08T08:00", "end": "2026-12-08T08:45"}
                        },
                        {"ids": [2]},
                        {}
                    ]
                },
                {"date": "2026-12-09"},
                {
                    "gridEntries": [
                        {"duration": {"start": "2026-12-10T08:00", "end": "2026-12-10T08:45"}}
                    ]
                }
            ]
        });

        let (lessons, skipped) = parse_lessons(&data).unwrap();
        assert_eq!(lessons.len(), 1);
        assert_eq!(skipped, 4);
    }

    #[test]
    fn empty_days_is_ok_but_missing_days_is_an_error() {
        let (lessons, skipped) = parse_lessons(&json!({"days": []})).unwrap();
        assert!(lessons.is_empty());
        assert_eq!(skipped, 0);
        assert!(parse_lessons(&json!({})).is_err());
        assert_eq!(parse_lessons(&json!({})).unwrap_err().kind, ErrorKind::Data);
    }

    #[test]
    fn placeholder_and_empty_values_are_not_usable() {
        assert_eq!(usable_value(None), None);
        assert_eq!(usable_value(Some(String::new())), None);
        assert_eq!(
            usable_value(Some(
                "https://<your-school>.webuntis.com/WebUntis".to_owned()
            )),
            None
        );
        assert_eq!(usable_value(Some("<school-name>".to_owned())), None);
        assert_eq!(
            usable_value(Some("https://example.webuntis.com/WebUntis".to_owned())),
            Some("https://example.webuntis.com/WebUntis".to_owned())
        );
    }

    #[test]
    fn profiles_require_all_core_fields_without_defaults() {
        let profiles = parse_profiles(valid_vars()).unwrap();
        let default = profiles.get("default").expect("default profile");
        assert_eq!(default.school, "example");
        assert_eq!(
            default.cache_ttl,
            Duration::from_secs(DEFAULT_CACHE_TTL_SECS)
        );

        let missing_server = parse_profiles(var_pairs(&[
            ("WEBUNTIS_SCHOOL", "example"),
            ("WEBUNTIS_USER", "student"),
            ("WEBUNTIS_PASSWORD", "secret"),
        ]))
        .unwrap_err();
        assert_eq!(missing_server.kind, ErrorKind::Config);
        assert!(missing_server.message.contains("WEBUNTIS_SERVER_BASE"));

        let placeholder = parse_profiles(var_pairs(&[
            (
                "WEBUNTIS_SERVER_BASE",
                "https://<your-school>.webuntis.com/WebUntis",
            ),
            ("WEBUNTIS_SCHOOL", "example"),
            ("WEBUNTIS_USER", "student"),
            ("WEBUNTIS_PASSWORD", "secret"),
        ]))
        .unwrap_err();
        assert!(placeholder.message.contains("WEBUNTIS_SERVER_BASE"));

        assert!(parse_profiles(var_pairs(&[])).is_err());
    }

    #[test]
    fn prefixed_profiles_are_parsed_independently() {
        let mut vars = valid_vars();
        vars.extend(var_pairs(&[
            (
                "WEBUNTIS_WORK_SERVER_BASE",
                "https://work.example.com/WebUntis",
            ),
            ("WEBUNTIS_WORK_SCHOOL", "work"),
            ("WEBUNTIS_WORK_USER", "other"),
            ("WEBUNTIS_WORK_PASSWORD", "secret2"),
            ("WEBUNTIS_WORK_CACHE_TTL_SECS", "0"),
        ]));
        let profiles = parse_profiles(vars).unwrap();
        assert_eq!(profiles.len(), 2);
        let work = profiles.get("work").expect("work profile");
        assert_eq!(work.school, "work");
        assert_eq!(work.cache_ttl, Duration::ZERO);
    }

    #[test]
    fn chunk_ranges_splits_at_63_day_windows() {
        let start = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let exact = chunk_ranges(start, start + chrono::Duration::days(62));
        assert_eq!(exact.len(), 1);
        let long = chunk_ranges(start, NaiveDate::from_ymd_opt(2026, 4, 10).unwrap());
        assert_eq!(long.len(), 2);
        assert_eq!(long[0].1 - long[0].0, chrono::Duration::days(62));
        assert_eq!(long[1].0 - long[0].1, chrono::Duration::days(1));
        assert_eq!(long[1].1, NaiveDate::from_ymd_opt(2026, 4, 10).unwrap());
    }

    #[test]
    fn extracts_items_from_common_containers() {
        assert_eq!(extract_items(&json!([1, 2]), &["items"]).len(), 2);
        assert_eq!(
            extract_items(&json!({"homeworks": [{"id": 1}]}), &["homeworks"]).len(),
            1
        );
        assert_eq!(
            extract_items(
                &json!({"data": {"absences": [{"id": 1}]}}),
                &["absences", "data"]
            )
            .len(),
            1
        );
        assert!(extract_items(&json!({"other": []}), &["items"]).is_empty());
    }

    #[test]
    fn parses_flexible_absence_shapes() {
        let raw = json!({
            "id": 7,
            "startDate": 20261207,
            "endDate": 20261208,
            "startTime": 740,
            "endTime": 915,
            "studentName": "Ada",
            "reason": "ill",
            "text": "certificate handed in",
            "excuseStatus": "excused",
            "isExcused": true
        });
        let absence = parse_absence(&raw).expect("absence");
        assert_eq!(absence.start_date, "2026-12-07");
        assert_eq!(absence.end_date, "2026-12-08");
        assert_eq!(absence.start_time, "07:40");
        assert_eq!(absence.end_time, "09:15");
        assert_eq!(absence.reason, "ill");
        assert!(absence.is_excused);
        assert_eq!(absence.excuse_status, "excused");
        assert!(parse_absence(&json!({"id": 1})).is_none());
    }

    #[test]
    fn error_display_includes_kind_code() {
        let error = UntisError::auth("bad credentials");
        assert_eq!(error.to_string(), "[AUTH] bad credentials");
    }

    struct MockCounters {
        logins: AtomicUsize,
        tokens: AtomicUsize,
        entries: AtomicUsize,
    }

    fn handle_mock_connection(mut stream: std::net::TcpStream, counters: Arc<MockCounters>) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    buffer.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&buffer);
                    let Some(header_end) = text.find("\r\n\r\n") else {
                        continue;
                    };
                    let content_length = text
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.trim().eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if buffer.len() >= header_end + 4 + content_length {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let request = String::from_utf8_lossy(&buffer);
        let first_line = request.lines().next().unwrap_or_default();
        let body = if first_line.contains("j_spring_security_check") {
            counters.logins.fetch_add(1, Ordering::SeqCst);
            "ok".to_owned()
        } else if first_line.contains("api/token/new") {
            counters.tokens.fetch_add(1, Ordering::SeqCst);
            "\"mock-token\"".to_owned()
        } else if first_line.contains("timetable/filter") {
            "{\"preSelected\":{\"id\":42}}".to_owned()
        } else if first_line.contains("timetable/entries") {
            counters.entries.fetch_add(1, Ordering::SeqCst);
            json!({
                "days": [{
                    "date": "2026-12-07",
                    "gridEntries": [
                        {
                            "ids": [1],
                            "duration": {"start": "2026-12-07T08:00", "end": "2026-12-07T08:45"},
                            "status": "REGULAR",
                            "type": "ls",
                            "position1": [{
                                "current": {"id": 2, "type": "SUBJECT", "shortName": "M", "longName": "Math"},
                                "removed": null
                            }]
                        },
                        {"ids": [99]}
                    ]
                }]
            })
            .to_string()
        } else {
            "{}".to_owned()
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    #[tokio::test]
    async fn caches_token_and_timetable_against_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let port = listener.local_addr().expect("mock addr").port();
        let counters = Arc::new(MockCounters {
            logins: AtomicUsize::new(0),
            tokens: AtomicUsize::new(0),
            entries: AtomicUsize::new(0),
        });
        let server_counters = counters.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => handle_mock_connection(stream, server_counters.clone()),
                    Err(_) => break,
                }
            }
        });

        let mut configs = BTreeMap::new();
        configs.insert(
            "default".to_owned(),
            ProfileConfig {
                name: "default".to_owned(),
                server_base: format!("http://127.0.0.1:{port}/WebUntis"),
                school: "mock".to_owned(),
                username: "mock-user".to_owned(),
                password: "mock-password".to_owned(),
                user_agent: "Mozilla/5.0".to_owned(),
                cache_ttl: Duration::from_secs(DEFAULT_CACHE_TTL_SECS),
            },
        );
        let client = UntisClient::from_configs(configs).expect("client from mock config");
        let start = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let end = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let first = client
            .fetch_timetable(None, start, end)
            .await
            .expect("first fetch");
        let second = client
            .fetch_timetable(None, start, end)
            .await
            .expect("second fetch (cached)");

        assert_eq!(first.lessons.len(), 1);
        assert_eq!(first.skipped_entries, 1);
        assert_eq!(first.lessons[0].subjects[0].name, "M");
        assert_eq!(second.lessons.len(), 1);
        assert_eq!(counters.logins.load(Ordering::SeqCst), 1);
        assert_eq!(counters.tokens.load(Ordering::SeqCst), 1);
        assert_eq!(counters.entries.load(Ordering::SeqCst), 1);
    }
}
