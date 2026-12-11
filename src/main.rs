use chrono::{Datelike, Duration, Local, NaiveDate};
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{
        router::tool::ToolRouter,
        wrapper::{Json, Parameters},
    },
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars::JsonSchema,
    tool, tool_handler, tool_router,
    transport::stdio,
};
use serde::Deserialize;
use std::{env, error::Error, path::PathBuf};
use webuntis_timetable_mcp::untis::{
    AbsencesResult, ItemsResult, MessagesResult, SubstitutionResult, TimetableResult, UntisClient,
};

#[derive(Debug, Deserialize, JsonSchema)]
struct DateRangeArgs {
    #[schemars(
        description = "First day to fetch, in YYYY-MM-DD format. Defaults depend on the tool (see tool description)."
    )]
    start: Option<String>,
    #[schemars(
        description = "Last day to fetch, in YYYY-MM-DD format. Defaults depend on the tool (see tool description). Long ranges are fetched in internal 63-day windows."
    )]
    end: Option<String>,
    #[schemars(
        description = "Optional configured profile/account name (e.g. from WEBUNTIS_<NAME>_USER variables in .env). Omit for the default profile."
    )]
    account: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct AccountArgs {
    #[schemars(
        description = "Optional configured profile/account name (e.g. from WEBUNTIS_<NAME>_USER variables in .env). Omit for the default profile."
    )]
    account: Option<String>,
}

#[derive(Clone)]
struct WebUntisServer {
    untis: UntisClient,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl WebUntisServer {
    #[tool(
        description = "Fetch the configured WebUntis account's timetable (subjects, teachers, rooms, cancellations, substitutions, room changes and notes). Dates are optional YYYY-MM-DD; omit them for Monday to Friday of the current week. Long ranges are fetched automatically in 63-day windows.",
        annotations(
            title = "Get timetable",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn get_timetable(
        &self,
        Parameters(args): Parameters<DateRangeArgs>,
    ) -> Result<Json<TimetableResult>, String> {
        let (start, end) = resolve_range(&args, monday_of(Local::now().date_naive()), 4)?;
        self.untis
            .fetch_timetable(args.account.as_deref(), start, end)
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }

    #[tool(
        description = "Fetch only lessons that changed: cancellations, substitutions and room changes. Dates are optional YYYY-MM-DD; omit them for Monday to Friday of the current week.",
        annotations(
            title = "Get substitutions",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn get_substitutions(
        &self,
        Parameters(args): Parameters<DateRangeArgs>,
    ) -> Result<Json<SubstitutionResult>, String> {
        let (start, end) = resolve_range(&args, monday_of(Local::now().date_naive()), 4)?;
        self.untis
            .fetch_substitutions(args.account.as_deref(), start, end)
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }

    #[tool(
        description = "Fetch homework assignments. Dates are optional YYYY-MM-DD; omit them for today plus the following 6 days. Items are returned as provided by WebUntis.",
        annotations(
            title = "Get homework",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn get_homework(
        &self,
        Parameters(args): Parameters<DateRangeArgs>,
    ) -> Result<Json<ItemsResult>, String> {
        let (start, end) = resolve_range(&args, Local::now().date_naive(), 6)?;
        self.untis
            .fetch_homework(args.account.as_deref(), start, end)
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }

    #[tool(
        description = "Fetch exams and tests. Dates are optional YYYY-MM-DD; omit them for today plus the following 29 days. Items are returned as provided by WebUntis.",
        annotations(
            title = "Get exams",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn get_exams(
        &self,
        Parameters(args): Parameters<DateRangeArgs>,
    ) -> Result<Json<ItemsResult>, String> {
        let (start, end) = resolve_range(&args, Local::now().date_naive(), 29)?;
        self.untis
            .fetch_exams(args.account.as_deref(), start, end)
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }

    #[tool(
        description = "Fetch the student's registered absences and excuse status. Dates are optional YYYY-MM-DD; omit them for today plus the following 29 days.",
        annotations(
            title = "Get absences",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn get_absences(
        &self,
        Parameters(args): Parameters<DateRangeArgs>,
    ) -> Result<Json<AbsencesResult>, String> {
        let (start, end) = resolve_range(&args, Local::now().date_naive(), 29)?;
        self.untis
            .fetch_absences(args.account.as_deref(), start, end)
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }

    #[tool(
        description = "Fetch inbox messages/notifications from WebUntis.",
        annotations(
            title = "Get messages",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn get_messages(
        &self,
        Parameters(args): Parameters<AccountArgs>,
    ) -> Result<Json<MessagesResult>, String> {
        self.untis
            .fetch_messages(args.account.as_deref())
            .await
            .map(Json)
            .map_err(|error| error.to_string())
    }
}

#[tool_handler]
impl ServerHandler for WebUntisServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(
                "Read-only WebUntis access for the locally configured account(s). Use get_timetable for the schedule, get_substitutions for cancellations, substitutions and room changes, and get_homework, get_exams, get_absences and get_messages for schoolwork and inbox. Dates are optional YYYY-MM-DD values; omit them for sensible defaults. Report concrete dates, times, subjects, teachers and rooms from the results, include cancellations and notes, and say so when nothing is returned. Credentials are configured locally in a .env file — never ask the user for them.",
            )
            .with_server_info(Implementation::new(
                "webuntis-timetable-mcp",
                env!("CARGO_PKG_VERSION"),
            ))
    }
}

fn monday_of(today: NaiveDate) -> NaiveDate {
    today - Duration::days(i64::from(today.weekday().num_days_from_monday()))
}

fn parse_date(value: Option<&str>, label: &str, fallback: NaiveDate) -> Result<NaiveDate, String> {
    match value {
        None => Ok(fallback),
        Some(value) => NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .ok()
            .filter(|parsed| parsed.format("%Y-%m-%d").to_string() == value)
            .ok_or_else(|| format!("{label} must be a date in YYYY-MM-DD format.")),
    }
}

fn validate_range(start: NaiveDate, end: NaiveDate) -> Result<(), String> {
    if end < start {
        return Err("end must be on or after start.".to_owned());
    }
    Ok(())
}

fn resolve_range(
    args: &DateRangeArgs,
    default_start: NaiveDate,
    default_span_days: i64,
) -> Result<(NaiveDate, NaiveDate), String> {
    let start = parse_date(args.start.as_deref(), "start", default_start)?;
    let end = parse_date(
        args.end.as_deref(),
        "end",
        start + Duration::days(default_span_days),
    )?;
    validate_range(start, end)?;
    Ok((start, end))
}

fn env_file_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(exe) = env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join(".env"));
        let is_cargo_layout = matches!(
            exe_dir.file_name().and_then(|name| name.to_str()),
            Some("release" | "debug")
        ) && matches!(
            exe_dir
                .parent()
                .and_then(|parent| parent.file_name())
                .and_then(|name| name.to_str()),
            Some("target")
        );
        if is_cargo_layout {
            candidates.push(exe_dir.join("../..").join(".env"));
        }
    }

    if let Some(config_home) = env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    {
        candidates.push(config_home.join("webuntis-timetable-mcp").join(".env"));
    }

    if let Some(appdata) = env::var_os("APPDATA").filter(|value| !value.is_empty()) {
        candidates.push(
            PathBuf::from(appdata)
                .join("webuntis-timetable-mcp")
                .join(".env"),
        );
    }

    if let Some(userprofile) = env::var_os("USERPROFILE").filter(|value| !value.is_empty()) {
        candidates.push(
            PathBuf::from(userprofile)
                .join(".config")
                .join("webuntis-timetable-mcp")
                .join(".env"),
        );
    }

    candidates
}

fn load_environment() -> Result<(), Box<dyn Error>> {
    if let Ok(env_file) = env::var("WEBUNTIS_ENV_FILE")
        && !env_file.is_empty()
    {
        dotenvy::from_path(env_file)?;
        return Ok(());
    }

    for candidate in env_file_candidates() {
        if candidate.is_file() {
            dotenvy::from_path(candidate)?;
            return Ok(());
        }
    }

    if let Err(error) = dotenvy::dotenv() {
        if error.not_found() {
            return Ok(());
        }
        return Err(Box::new(error));
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    load_environment()?;
    let untis = UntisClient::from_env()?;
    WebUntisServer {
        untis,
        tool_router: WebUntisServer::tool_router(),
    }
    .serve(stdio())
    .await?
    .waiting()
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn dates_default_to_monday_and_friday_of_current_week() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        let monday = monday_of(today);
        let start = parse_date(None, "start", monday).unwrap();
        let end = parse_date(None, "end", start + Duration::days(4)).unwrap();

        assert_eq!(start.to_string(), "2026-12-07");
        assert_eq!(end.to_string(), "2026-12-11");
    }

    #[test]
    fn dates_reject_non_iso_and_invalid_ranges() {
        let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        assert!(parse_date(Some("next Monday"), "start", monday).is_err());
        assert!(validate_range(monday, monday - Duration::days(1)).is_err());
        assert!(validate_range(monday, monday + Duration::days(365)).is_ok());
    }

    #[test]
    fn resolve_range_applies_default_span_from_start() {
        let args = DateRangeArgs {
            start: Some("2026-12-07".to_owned()),
            end: None,
            account: None,
        };
        let fallback = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let (start, end) = resolve_range(&args, fallback, 29).unwrap();
        assert_eq!(start.to_string(), "2026-12-07");
        assert_eq!(end.to_string(), "2027-01-05");
    }
}
