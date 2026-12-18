use crate::{
    office::validate_hash,
    profile::{digest, validate_relative_path},
};
use agent_core::{JournalState, RunReport, RunStatus, ToolJournalEntry};
use agent_executor_local::Workspace;
use agent_protocol::AuthorizationStatus;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_VERIFICATION_BYTES: usize = 2 * 1024 * 1024;
const PROCESS_BACKEND: &str = "linux-namespaces-chroot-seccomp-v1";

/// Supplied explicitly by the host. Never infer acceptance requirements from a
/// model's final answer or load an automatic contract from workspace content.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskContract {
    #[serde(default)]
    pub artifacts: Vec<ArtifactContract>,
    #[serde(default)]
    pub executions: Vec<ExecutionRequirement>,
}
impl TaskContract {
    pub fn validate(&self) -> Result<(), String> {
        if self.artifacts.is_empty() && self.executions.is_empty() {
            return Err("task verification requires at least one explicit check".into());
        }
        if self.artifacts.len() > 64 || self.executions.len() > 32 {
            return Err("task verification exceeds its check limit".into());
        }
        let mut paths = BTreeSet::new();
        for artifact in &self.artifacts {
            validate_relative_path(&artifact.path)?;
            validate_hash(artifact.sha256.as_deref())?;
            if !paths.insert(&artifact.path)
                || artifact.min_bytes == 0
                || artifact.max_bytes > MAX_VERIFICATION_BYTES
                || artifact.min_bytes > artifact.max_bytes
                || artifact.required_text.len() > 64
                || artifact
                    .required_text
                    .iter()
                    .any(|s| s.is_empty() || s.len() > 65_536)
            {
                return Err("artifact contract contains invalid bounds or duplicate paths".into());
            }
            if (artifact.format == ArtifactFormat::Csv) != artifact.csv.is_some() {
                return Err(
                    "CSV artifacts require a CSV expectation, and other formats cannot use it"
                        .into(),
                );
            }
            if let Some(csv) = &artifact.csv {
                let mut columns = BTreeSet::new();
                if csv.header.is_empty()
                    || csv.header.len() > 64
                    || csv.rows > 10_000
                    || csv
                        .header
                        .iter()
                        .any(|name| name.is_empty() || !columns.insert(name))
                    || csv
                        .integer_sums
                        .keys()
                        .any(|name| !csv.header.contains(name))
                {
                    return Err("invalid CSV verification expectation".into());
                }
            }
        }
        for execution in &self.executions {
            if !matches!(
                execution.tool_name.as_str(),
                "shell_run" | "git_status" | "git_diff"
            ) || !execution.arguments.is_object()
                || execution.stdout_contains.len() > 32
                || execution
                    .stdout_contains
                    .iter()
                    .any(|s| s.is_empty() || s.len() > 65_536)
            {
                return Err("invalid execution proof requirement".into());
            }
        }
        Ok(())
    }
    pub fn parse_json(text: &str) -> Result<Self, String> {
        if text.len() > 262_144 {
            return Err("task contract exceeds its byte limit".into());
        }
        let contract: Self =
            serde_json::from_str(text).map_err(|_| "invalid task contract JSON")?;
        contract.validate()?;
        Ok(contract)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactFormat {
    Text,
    Markdown,
    Csv,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactContract {
    pub path: String,
    pub format: ArtifactFormat,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default = "min_bytes")]
    pub min_bytes: usize,
    #[serde(default = "max_bytes")]
    pub max_bytes: usize,
    #[serde(default)]
    pub required_text: Vec<String>,
    #[serde(default)]
    pub csv: Option<CsvExpectation>,
}
fn min_bytes() -> usize {
    1
}
fn max_bytes() -> usize {
    MAX_VERIFICATION_BYTES
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CsvExpectation {
    pub header: Vec<String>,
    pub rows: usize,
    #[serde(default)]
    pub integer_sums: BTreeMap<String, i64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionRequirement {
    pub tool_name: String,
    pub arguments: Value,
    pub exit_code: i32,
    #[serde(default)]
    pub stdout_contains: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VerificationCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct ArtifactVerification {
    pub path: String,
    pub passed: bool,
    pub observed_sha256: Option<String>,
    pub observed_bytes: Option<usize>,
    pub checks: Vec<VerificationCheck>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ExecutionVerification {
    pub tool_name: String,
    pub passed: bool,
    pub journal_key: Option<String>,
    pub detail: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct VerificationReport {
    pub passed: bool,
    pub session_id: String,
    pub run_id: u64,
    pub run_completed: bool,
    pub artifacts: Vec<ArtifactVerification>,
    pub executions: Vec<ExecutionVerification>,
}

pub fn verify_task(
    workspace: &Workspace,
    contract: &TaskContract,
    run: &RunReport,
    journal: &[ToolJournalEntry],
) -> Result<VerificationReport, String> {
    contract.validate()?;
    let artifacts = contract
        .artifacts
        .iter()
        .map(|artifact| verify_artifact(workspace, artifact))
        .collect::<Vec<_>>();
    let executions = contract
        .executions
        .iter()
        .map(|requirement| verify_execution(requirement, run, journal))
        .collect::<Vec<_>>();
    let run_completed = run.status == RunStatus::Completed;
    Ok(VerificationReport {
        passed: run_completed
            && artifacts.iter().all(|a| a.passed)
            && executions.iter().all(|e| e.passed),
        session_id: run.session_id.clone(),
        run_id: run.run_id,
        run_completed,
        artifacts,
        executions,
    })
}
fn check(name: &str, passed: bool, detail: &str) -> VerificationCheck {
    VerificationCheck {
        name: name.into(),
        passed,
        detail: detail.into(),
    }
}
fn verify_artifact(workspace: &Workspace, contract: &ArtifactContract) -> ArtifactVerification {
    let mut report = ArtifactVerification {
        path: contract.path.clone(),
        passed: false,
        observed_sha256: None,
        observed_bytes: None,
        checks: Vec::new(),
    };
    let bytes = match workspace.read_bytes(&contract.path, contract.max_bytes) {
        Ok(bytes) => bytes,
        Err(_) => {
            report.checks.push(check("read",false,"artifact is missing, outside the safe workspace, not a regular file, or larger than the limit"));
            return report;
        }
    };
    report.observed_bytes = Some(bytes.len());
    let hash = digest(&bytes);
    report.observed_sha256 = Some(hash.clone());
    report.checks.push(check(
        "size",
        bytes.len() >= contract.min_bytes && bytes.len() <= contract.max_bytes,
        "observed file size checked against host bounds",
    ));
    if let Some(expected) = &contract.sha256 {
        report.checks.push(check(
            "sha256",
            hash.eq_ignore_ascii_case(expected),
            "observed bytes hashed independently and compared with the host expectation",
        ));
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(_) => {
            report
                .checks
                .push(check("utf8", false, "artifact is not valid UTF-8"));
            return report;
        }
    };
    report
        .checks
        .push(check("utf8", true, "artifact decoded as UTF-8"));
    for (index, needle) in contract.required_text.iter().enumerate() {
        report.checks.push(check(
            &format!("required_text_{}", index + 1),
            text.contains(needle),
            "required host-specified text checked in the saved artifact",
        ));
    }
    match contract.format {
        ArtifactFormat::Text => {}
        ArtifactFormat::Markdown => {
            let title = text
                .lines()
                .find(|line| !line.trim().is_empty())
                .is_some_and(|line| line.starts_with("# ") && !line[2..].trim().is_empty());
            report.checks.push(check(
                "markdown_title",
                contract.path.ends_with(".md") && title,
                "Markdown report has a .md path and a first-level title",
            ));
        }
        ArtifactFormat::Csv => {
            verify_csv(&bytes, contract.csv.as_ref().unwrap(), &mut report.checks)
        }
    }
    report.passed = report.checks.iter().all(|check| check.passed);
    report
}
fn verify_csv(bytes: &[u8], expected: &CsvExpectation, checks: &mut Vec<VerificationCheck>) {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(false)
        .from_reader(bytes);
    let header = match reader.headers() {
        Ok(header) => header.clone(),
        Err(_) => {
            checks.push(check("csv_parse", false, "CSV header could not be parsed"));
            return;
        }
    };
    let header_matches = header.iter().eq(expected.header.iter().map(String::as_str));
    checks.push(check(
        "csv_header",
        header_matches,
        "CSV header compared with the explicit ordered host header",
    ));
    let mut rows = 0usize;
    let mut sums = BTreeMap::<String, i64>::new();
    for column in expected.integer_sums.keys() {
        sums.insert(column.clone(), 0);
    }
    for row in reader.records() {
        let row = match row {
            Ok(row) => row,
            Err(_) => {
                checks.push(check(
                    "csv_parse",
                    false,
                    "CSV contains an invalid or nonrectangular record",
                ));
                return;
            }
        };
        rows += 1;
        if rows > 10_000 {
            checks.push(check(
                "csv_parse",
                false,
                "CSV row count exceeds the verifier bound",
            ));
            return;
        }
        if header_matches {
            for (name, total) in &mut sums {
                let index = expected
                    .header
                    .iter()
                    .position(|column| column == name)
                    .unwrap();
                let value = row.get(index).and_then(|cell| cell.parse::<i64>().ok());
                let Some(sum) = value.and_then(|value| total.checked_add(value)) else {
                    checks.push(check(
                        "csv_integer_sum",
                        false,
                        "CSV aggregate contains non-integer data or overflows i64",
                    ));
                    return;
                };
                *total = sum;
            }
        }
    }
    checks.push(check(
        "csv_parse",
        true,
        "CSV records parsed independently with consistent width",
    ));
    checks.push(check(
        "csv_rows",
        rows == expected.rows,
        "observed data rows compared with the host expectation",
    ));
    for (name, expected_total) in &expected.integer_sums {
        checks.push(check(
            "csv_integer_sum",
            header_matches && sums.get(name) == Some(expected_total),
            "independently recomputed integer column total compared with the host expectation",
        ));
    }
}
fn verify_execution(
    requirement: &ExecutionRequirement,
    run: &RunReport,
    journal: &[ToolJournalEntry],
) -> ExecutionVerification {
    let entry = journal.iter().find(|entry| {
        if entry.ids.session_id != run.session_id
            || entry.ids.run_id != run.run_id
            || entry.ids.turn_id != run.turn_id
            || entry.call.name != requirement.tool_name
            || entry.state != JournalState::Succeeded
            || entry
                .authorization
                .as_ref()
                .is_none_or(|a| a.status != AuthorizationStatus::Allowed)
        {
            return false;
        }
        let args = serde_json::from_str::<Value>(&entry.call.arguments).ok();
        if args.as_ref() != Some(&requirement.arguments)
            || entry
                .prepared
                .as_ref()
                .is_none_or(|p| p.arguments != requirement.arguments)
        {
            return false;
        }
        let Some(result) = entry.result.as_ref().filter(|result| {
            !result.is_error && result.call_id == entry.call.id && result.name == entry.call.name
        }) else {
            return false;
        };
        let value = &result.output;
        value.get("executed").and_then(Value::as_bool) == Some(true)
            && value.get("isolation_backend").and_then(Value::as_str) == Some(PROCESS_BACKEND)
            && value.get("exit_code").and_then(Value::as_i64) == Some(requirement.exit_code.into())
            && value.get("timed_out").and_then(Value::as_bool) == Some(false)
            && value.get("cancelled").and_then(Value::as_bool) == Some(false)
            && (requirement.stdout_contains.is_empty()
                || (value.get("output_truncated").and_then(Value::as_bool) == Some(false)
                    && value
                        .get("stdout")
                        .and_then(Value::as_str)
                        .is_some_and(|output| {
                            requirement
                                .stdout_contains
                                .iter()
                                .all(|text| output.contains(text))
                        })))
    });
    ExecutionVerification {tool_name:requirement.tool_name.clone(),passed:entry.is_some(),journal_key:entry.map(|entry|entry.key.clone()),detail:if entry.is_some(){"matched a completed, authorized, isolated execution in this run with the exact host-specified arguments"}else{"no matching successful isolated execution in this run; model claims and previous-run results are not evidence"}.into()}
}
