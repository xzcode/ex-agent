use crate::profile::{digest, validate_relative_path};
use agent_core::{CancellationToken, ExecutionBoundary, ToolExecutor};
use agent_executor_local::{Workspace, WriteCondition};
use agent_protocol::{
    AccessRequest, ExecutionContext, PreparedToolCall, ToolDefinition, ToolDescriptor, ToolEffect,
    ToolExecutionContext,
};
use agent_tools::{NativeTool, NativeToolError, NativeToolFuture, ToolRegistry};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::Arc};

pub const OFFICE_TOOL_NAMES: &[&str] = &["office_write_report", "office_write_csv"];
const MAX_ARTIFACT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportSection {
    pub heading: String,
    pub body: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportInput {
    pub path: String,
    pub title: String,
    pub sections: Vec<ReportSection>,
    #[serde(default)]
    pub expected_sha256: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CsvInput {
    pub path: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    #[serde(default)]
    pub expected_sha256: Option<String>,
}

/// The generated file is real Markdown. Body text is user data, not a program.
pub fn render_report(input: &ReportInput) -> Result<Vec<u8>, String> {
    validate_artifact_path(&input.path, ".md")?;
    validate_hash(input.expected_sha256.as_deref())?;
    validate_heading(&input.title)?;
    if input.sections.is_empty() || input.sections.len() > 64 {
        return Err("report requires 1–64 sections".into());
    }
    let mut output = format!("# {}\n", input.title);
    for section in &input.sections {
        validate_heading(&section.heading)?;
        if section.body.trim().is_empty() || section.body.contains('\0') {
            return Err("report sections require nonempty text without NUL".into());
        }
        output.push_str(&format!(
            "\n## {}\n\n{}\n",
            section.heading,
            section.body.trim_end()
        ));
        if output.len() > MAX_ARTIFACT_BYTES {
            return Err("report exceeds the artifact byte limit".into());
        }
    }
    Ok(output.into_bytes())
}

/// CRLF records, quoted commas/newlines and doubled quotes, with one rectangular
/// header. JSON null maps to an empty cell; scalar values preserve their text.
pub fn render_csv(input: &CsvInput) -> Result<Vec<u8>, String> {
    validate_artifact_path(&input.path, ".csv")?;
    validate_hash(input.expected_sha256.as_deref())?;
    if input.columns.is_empty() || input.columns.len() > 64 || input.rows.len() > 10_000 {
        return Err("CSV dimensions exceed supported limits".into());
    }
    let mut seen = BTreeSet::new();
    for column in &input.columns {
        if column.trim().is_empty()
            || column.len() > 256
            || column.contains(['\0', '\r', '\n'])
            || !seen.insert(column)
        {
            return Err("CSV headers must be distinct, nonempty single-line strings".into());
        }
    }
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(Vec::new());
    let columns = input
        .columns
        .iter()
        .map(|value| spreadsheet_text(value))
        .collect::<Vec<_>>();
    if columns.iter().collect::<BTreeSet<_>>().len() != columns.len() {
        return Err("CSV headers collide after formula text escaping".into());
    }
    writer
        .write_record(columns)
        .map_err(|_| "CSV header could not be encoded")?;
    for row in &input.rows {
        if row.len() != input.columns.len() {
            return Err("CSV row width does not match its header".into());
        }
        let cells = row.iter().map(cell_text).collect::<Result<Vec<_>, _>>()?;
        writer
            .write_record(cells)
            .map_err(|_| "CSV row could not be encoded")?;
        writer
            .flush()
            .map_err(|_| "CSV buffer could not be flushed")?;
        if writer.get_ref().len() > MAX_ARTIFACT_BYTES {
            return Err("CSV exceeds the artifact byte limit".into());
        }
    }
    writer
        .into_inner()
        .map_err(|_| "CSV output could not be completed".into())
}
fn cell_text(value: &Value) -> Result<String, String> {
    match value {
        Value::Null => Ok(String::new()),
        Value::String(value) if !value.contains('\0') && value.len() <= 65_536 => {
            Ok(spreadsheet_text(value))
        }
        Value::Number(_) | Value::Bool(_) => Ok(value.to_string()),
        _ => Err("CSV cells must be bounded scalar values without NUL".into()),
    }
}
fn formula_like(value: &str) -> bool {
    value
        .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .starts_with(['=', '+', '-', '@'])
        || value.starts_with(['\t', '\r', '\n'])
}
fn spreadsheet_text(value: &str) -> String {
    if formula_like(value) {
        format!("'{value}")
    } else {
        value.into()
    }
}
pub fn csv_formula_escape_count(input: &CsvInput) -> usize {
    input
        .columns
        .iter()
        .filter(|value| formula_like(value))
        .count()
        + input
            .rows
            .iter()
            .flatten()
            .filter(|value| value.as_str().is_some_and(formula_like))
            .count()
}
fn validate_heading(value: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err("report headings must be bounded, nonempty single-line text".into());
    }
    Ok(())
}
fn validate_artifact_path(path: &str, extension: &str) -> Result<(), String> {
    validate_relative_path(path)?;
    if !path.ends_with(extension) {
        return Err("artifact path has the wrong extension".into());
    }
    Ok(())
}
pub(crate) fn validate_hash(hash: Option<&str>) -> Result<(), String> {
    if hash.is_some_and(|hash| hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err("expected SHA-256 must contain 64 hexadecimal characters".into());
    }
    Ok(())
}

pub struct OfficeBoundary {
    workspace: Arc<Workspace>,
    descriptors: Vec<ToolDescriptor>,
}
impl ExecutionBoundary for OfficeBoundary {
    fn check(&self, action: &PreparedToolCall, context: &ExecutionContext) -> Result<(), String> {
        self.workspace.check_scope(context)?;
        if !self.descriptors.contains(&action.descriptor)
            || action.descriptor.definition.name != action.call.name
            || action.descriptor.effect != ToolEffect::SideEffect
        {
            return Err("office action does not match its registered workspace backend".into());
        }
        let extension = match action.call.name.as_str() {
            "office_write_report" => ".md",
            "office_write_csv" => ".csv",
            _ => return Err("unknown office backend action".into()),
        };
        let path = action
            .arguments
            .get("path")
            .and_then(Value::as_str)
            .ok_or("artifact path is required")?;
        validate_artifact_path(path, extension)?;
        if action.requirements != vec![AccessRequest::WritePath { path: path.into() }] {
            return Err("office action capability request was changed".into());
        }
        Ok(())
    }
}

pub fn register_office_tools(
    registry: &ToolRegistry,
    workspace: Arc<Workspace>,
) -> Result<Arc<OfficeBoundary>, String> {
    if registry
        .catalog()
        .iter()
        .any(|tool| OFFICE_TOOL_NAMES.contains(&tool.definition.name.as_str()))
    {
        return Err("office tools are already registered".into());
    }
    registry.register_native(Box::new(OfficeTool {
        workspace: workspace.clone(),
        kind: OfficeKind::Report,
    }))?;
    if let Err(error) = registry.register_native(Box::new(OfficeTool {
        workspace: workspace.clone(),
        kind: OfficeKind::Csv,
    })) {
        let _ = registry.unregister("office_write_report");
        return Err(error);
    }
    let descriptors = registry
        .catalog()
        .into_iter()
        .filter(|tool| OFFICE_TOOL_NAMES.contains(&tool.definition.name.as_str()))
        .collect();
    Ok(Arc::new(OfficeBoundary {
        workspace,
        descriptors,
    }))
}
#[derive(Clone, Copy)]
enum OfficeKind {
    Report,
    Csv,
}
struct OfficeTool {
    workspace: Arc<Workspace>,
    kind: OfficeKind,
}
impl NativeTool for OfficeTool {
    fn definition(&self) -> ToolDefinition {
        let path = json!({"type":"string","minLength":1,"maxLength":4096});
        let expected_hash =
            json!({"anyOf":[{"type":"null"},{"type":"string","pattern":"^[0-9a-fA-F]{64}$"}]});
        let (name, description, properties, required) = match self.kind {
            OfficeKind::Report => (
                "office_write_report",
                "Write a Markdown report inside the workspace. Omit expected_sha256 only when creating a new file; existing files require their exact current SHA-256. Requires host write authorization.",
                json!({"path":path,"title":{"type":"string","minLength":1,"maxLength":512},"sections":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","properties":{"heading":{"type":"string","minLength":1,"maxLength":512},"body":{"type":"string","minLength":1,"maxLength":1048576}},"required":["heading","body"],"additionalProperties":false}},"expected_sha256":expected_hash}),
                json!(["path","title","sections"]),
            ),
            OfficeKind::Csv => (
                "office_write_csv",
                "Write a rectangular UTF-8 CSV data file inside the workspace. Supports string, number, boolean and null cells. Requires host write authorization and expected_sha256 to replace an existing file.",
                json!({"path":path,"columns":{"type":"array","minItems":1,"maxItems":64,"uniqueItems":true,"items":{"type":"string","minLength":1,"maxLength":256}},"rows":{"type":"array","maxItems":10000,"items":{"type":"array","maxItems":64,"items":{"type":["string","number","boolean","null"]}}},"expected_sha256":expected_hash}),
                json!(["path","columns","rows"]),
            ),
        };
        ToolDefinition {
            name: name.into(),
            description: description.into(),
            input_schema: json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
        }
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::SideEffect
    }
    fn requirements(&self, arguments: &Value) -> Result<Vec<AccessRequest>, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .ok_or("artifact path is required")?;
        validate_artifact_path(
            path,
            match self.kind {
                OfficeKind::Report => ".md",
                OfficeKind::Csv => ".csv",
            },
        )?;
        Ok(vec![AccessRequest::WritePath { path: path.into() }])
    }
    fn execute<'a>(
        &'a self,
        arguments: &'a Value,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> NativeToolFuture<'a> {
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(NativeToolError::Cancelled);
            }
            self.workspace
                .check_scope(&context.execution)
                .map_err(NativeToolError::Failed)?;
            let (path, expected_hash, bytes, media_type, summary) = match self.kind {
                OfficeKind::Report => {
                    let input: ReportInput = serde_json::from_value(arguments.clone())
                        .map_err(|_| NativeToolError::Failed("invalid report arguments".into()))?;
                    let bytes = render_report(&input).map_err(NativeToolError::Failed)?;
                    let summary = json!({"title":input.title,"sections":input.sections.len()});
                    (
                        input.path,
                        input.expected_sha256,
                        bytes,
                        "text/markdown; charset=utf-8",
                        summary,
                    )
                }
                OfficeKind::Csv => {
                    let input: CsvInput = serde_json::from_value(arguments.clone())
                        .map_err(|_| NativeToolError::Failed("invalid CSV arguments".into()))?;
                    let bytes = render_csv(&input).map_err(NativeToolError::Failed)?;
                    let summary = json!({"columns":input.columns,"rows":input.rows.len(),"formula_escaped_cells":csv_formula_escape_count(&input)});
                    (
                        input.path,
                        input.expected_sha256,
                        bytes,
                        "text/csv; charset=utf-8; header=present",
                        summary,
                    )
                }
            };
            let size = bytes.len();
            let sha256 = digest(&bytes);
            let workspace = self.workspace.clone();
            let output_path = path.clone();
            let condition = expected_hash
                .map(|hash| WriteCondition::MatchSha256(hash.to_lowercase()))
                .unwrap_or(WriteCondition::CreateOnly);
            let task = tokio::task::spawn_blocking(move || {
                workspace.write_atomic(&path, &bytes, condition)
            });
            let change=tokio::select!{biased;
                _=cancellation.cancelled()=>return Err(NativeToolError::Unknown("artifact write was dispatched; its outcome requires verification".into())),
                result=task=>result.map_err(|_|NativeToolError::Unknown("artifact write task ended without a confirmed outcome".into()))?
            }.map_err(|error|if error.is_unknown(){NativeToolError::Unknown("artifact write outcome is uncertain; verify the saved path before continuing".into())}else{NativeToolError::Failed("artifact write was rejected or failed".into())})?;
            Ok(
                json!({"path":output_path,"media_type":media_type,"bytes":size,"sha256":sha256,"summary":summary,"change":change}),
            )
        })
    }
}
