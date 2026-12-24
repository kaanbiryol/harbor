use harbor_domain::WorkflowJob;
use serde::{Deserialize, Serialize};

mod archive;
mod navigation;

pub use archive::extract_workflow_log_archive;
pub use navigation::{
    LogNavigationRow, all_jobs_skipped, failed_step_sections, first_failed_section, navigation_rows,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum LogSeverity {
    Trace,
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LogLine {
    pub number: usize,
    pub severity: LogSeverity,
    pub text: String,
    #[serde(default)]
    pub job: Option<String>,
    #[serde(default)]
    pub step: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct LogChunk {
    #[serde(default)]
    format_version: u8,
    pub run_id: u64,
    /// A rerun's logs replace the ones of the attempt before it.
    #[serde(default)]
    pub run_attempt: Option<u64>,
    /// Loaded after the run finished and parsed with its jobs, so these logs no longer change.
    #[serde(default)]
    pub run_finished: bool,
    pub job_id: Option<u64>,
    pub lines: Vec<LogLine>,
    pub warning_line_indices: Vec<usize>,
    pub error_line_indices: Vec<usize>,
}

impl LogChunk {
    /// Older cached chunks must be reloaded to apply log normalization and step mapping.
    pub fn is_current_format(&self) -> bool {
        self.format_version == 1
    }
}

pub fn parse_workflow_log(run_id: u64, text: &str) -> LogChunk {
    let mut parser = WorkflowLogParser::new(run_id);
    parser.push(text);
    parser.finish()
}

/// Recovers step context when an archive contains combined job output instead of step files.
pub fn parse_workflow_log_with_jobs(run_id: u64, text: &str, jobs: &[WorkflowJob]) -> LogChunk {
    let mut chunk = parse_workflow_log(run_id, text);
    let mut jobs_by_name = std::collections::HashMap::new();
    for job in jobs {
        jobs_by_name.insert(job.name.clone(), job);
        jobs_by_name.insert(archive_name(&job.name), job);
    }
    for line in &mut chunk.lines {
        let Some(job) = line.job.as_ref().and_then(|name| jobs_by_name.get(name)) else {
            continue;
        };
        if let Some(step) = job.steps.iter().find(|step| {
            line.step
                .as_ref()
                .is_some_and(|name| *name == step.name || *name == archive_name(&step.name))
        }) {
            line.step = Some(step.name.clone());
        } else if matches!(line.step.as_deref(), Some("Output" | "UNKNOWN STEP") | None) {
            let timestamp = line
                .text
                .split_once(' ')
                .and_then(|(timestamp, _)| chrono::DateTime::parse_from_rfc3339(timestamp).ok());
            if let Some(timestamp) = timestamp {
                // The jobs API reports whole seconds; a step's final second can contain output.
                if let Some(step) = job
                    .steps
                    .iter()
                    .filter(|step| {
                        step.started_at.is_some_and(|start| start <= timestamp)
                            && step
                                .completed_at
                                .is_none_or(|end| timestamp.timestamp() <= end.timestamp())
                    })
                    .max_by_key(|step| (step.started_at, step.number))
                {
                    line.step = Some(step.name.clone());
                }
            }
        }
        line.job = Some(job.name.clone());
    }
    chunk
}

/// Log archives name job and step files with `/` replaced and some characters left out, so
/// names must be matched that way.
fn archive_name(name: &str) -> String {
    name.replace('/', "_")
        .replace([':', '"', '*', '\r', '\n'], "")
}

struct WorkflowLogParser {
    chunk: LogChunk,
    pending: String,
}

impl WorkflowLogParser {
    fn new(run_id: u64) -> Self {
        Self {
            chunk: LogChunk {
                format_version: 1,
                run_id,
                run_attempt: None,
                run_finished: false,
                job_id: None,
                lines: Vec::new(),
                warning_line_indices: Vec::new(),
                error_line_indices: Vec::new(),
            },
            pending: String::new(),
        }
    }

    fn push(&mut self, text: &str) {
        self.pending.push_str(text);
        let Some(complete_len) = self.pending.rfind('\n').map(|index| index + 1) else {
            return;
        };

        let mut complete = std::mem::take(&mut self.pending);
        self.pending = complete.split_off(complete_len);
        for line in complete.split_terminator('\n') {
            self.push_line(line.trim_end_matches('\r').to_string());
        }
    }

    fn finish(mut self) -> LogChunk {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.push_line(line);
        }
        self.chunk
    }

    fn push_line(&mut self, text: String) {
        let index = self.chunk.lines.len();
        let mut fields = text.splitn(3, '\t');
        let first = fields.next();
        let second = fields.next();
        let third = fields.next();
        let (job, step, mut text) = match (first, second, third) {
            (Some(job), Some(step), Some(output)) => (
                Some(job.to_string()),
                Some(step.to_string()),
                output.to_string(),
            ),
            _ => (None, None, text),
        };
        strip_terminal_sequences(&mut text);
        let severity = infer_severity(&text);
        let message_start = text
            .split_once(' ')
            .filter(|(prefix, _)| prefix.contains('T') && prefix.ends_with('Z'))
            .map_or(0, |(prefix, _)| prefix.len() + 1);
        let message = &text[message_start..];
        if message == "##[endgroup]" {
            return;
        }
        if let Some(marker) = ["##[group]", "##[command]"]
            .into_iter()
            .find(|marker| message.starts_with(marker))
        {
            text.drain(message_start..message_start + marker.len());
        }
        match severity {
            LogSeverity::Warning => self.chunk.warning_line_indices.push(index),
            LogSeverity::Error => self.chunk.error_line_indices.push(index),
            LogSeverity::Trace | LogSeverity::Info => {}
        }
        self.chunk.lines.push(LogLine {
            job,
            step,
            number: index + 1,
            severity,
            text,
        });
    }
}

fn strip_terminal_sequences(text: &mut String) {
    if !text.contains('\u{1b}') {
        return;
    }
    enum State {
        Text,
        Escape,
        ControlSequence,
        String,
        StringEscape,
    }
    let mut state = State::Text;
    text.retain(|character| {
        state = match state {
            State::Text if character != '\u{1b}' => return true,
            State::Text => State::Escape,
            State::Escape if character == '[' => State::ControlSequence,
            State::Escape if matches!(character, ']' | 'P' | '^' | '_') => State::String,
            State::Escape => State::Text,
            State::ControlSequence if ('@'..='~').contains(&character) => State::Text,
            State::ControlSequence => State::ControlSequence,
            State::String if character == '\u{7}' => State::Text,
            State::String if character == '\u{1b}' => State::StringEscape,
            State::String => State::String,
            State::StringEscape if character == '\\' => State::Text,
            State::StringEscape => State::String,
        };
        false
    });
}

fn infer_severity(line: &str) -> LogSeverity {
    if contains_ignore_ascii_case(line, "::error")
        || contains_ignore_ascii_case(line, "[error]")
        || contains_ignore_ascii_case(line, "error:")
    {
        LogSeverity::Error
    } else if contains_ignore_ascii_case(line, "::warning")
        || contains_ignore_ascii_case(line, "[warning]")
        || contains_ignore_ascii_case(line, "warning:")
    {
        LogSeverity::Warning
    } else if contains_ignore_ascii_case(line, "::debug")
        || contains_ignore_ascii_case(line, "[debug]")
        || contains_ignore_ascii_case(line, "trace:")
    {
        LogSeverity::Trace
    } else {
        LogSeverity::Info
    }
}

fn contains_ignore_ascii_case(value: &str, pattern: &str) -> bool {
    value
        .as_bytes()
        .windows(pattern.len())
        .any(|window| window.eq_ignore_ascii_case(pattern.as_bytes()))
}

/// Returns source line indices without copying log output.
pub fn filter_log_lines(
    chunk: &LogChunk,
    section: Option<&(String, Option<String>)>,
    query: &str,
) -> Vec<usize> {
    let query = query.to_lowercase();
    let archive_job = section.map(|(job, _)| archive_name(job));
    chunk
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            section.is_none_or(|(job, step)| {
                (line.job.as_ref() == Some(job) || line.job.as_ref() == archive_job.as_ref())
                    && step
                        .as_ref()
                        .is_none_or(|step| line.step.as_ref() == Some(step))
            }) && (query.is_empty() || contains_lowercase_query(&line.text, &query))
        })
        .map(|(index, _)| index)
        .collect()
}

// Avoids allocating a lowercase copy of every line when both sides are ASCII; non-ASCII lines
// fall back to Unicode lowercasing because characters like the Kelvin sign lowercase to ASCII.
fn contains_lowercase_query(text: &str, lowercase_query: &str) -> bool {
    if text.is_ascii() && lowercase_query.is_ascii() {
        contains_ignore_ascii_case(text, lowercase_query)
    } else {
        text.to_lowercase().contains(lowercase_query)
    }
}

/// Returns the position within `indices` of the longest line, which sizes horizontal scrolling.
pub fn widest_line_position(chunk: &LogChunk, indices: &[usize]) -> Option<usize> {
    indices
        .iter()
        .enumerate()
        .filter_map(|(position, index)| {
            chunk
                .lines
                .get(*index)
                .map(|line| (position, line.text.chars().count()))
        })
        .max_by_key(|(_, width)| *width)
        .map(|(position, _)| position)
}

pub fn joined_log_text(chunk: &LogChunk, indices: &[usize]) -> String {
    indices
        .iter()
        .filter_map(|index| chunk.lines.get(*index))
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests;
