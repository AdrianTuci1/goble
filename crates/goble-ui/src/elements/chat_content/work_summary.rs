//! The short natural-language summary of a turn's tool run.
//!
//! Knowledge Work draws this instead of the individual tool rows, but the
//! app computes and stores it in both interface layouts: switching layouts is
//! a rendering change, never a history rebuild. The summary is deliberately
//! plain — counts of what the agent did, in the order the work dominates — so
//! it reads as a sentence rather than as a second log.

use super::ToolCall;
use goble_core::harness::{tool_kind_for, ToolKind};

/// Counts of what one run of tool calls did, by family. A call no family
/// claims still counts as a step, so a summary never reads "nothing happened"
/// beside a visible tool row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct WorkCounts {
    files_read: usize,
    files_changed: usize,
    commands: usize,
    searches: usize,
    web: usize,
    agents: usize,
    other: usize,
}

impl WorkCounts {
    fn of(calls: &[ToolCall]) -> Self {
        let mut counts = Self::default();
        for call in calls {
            match tool_kind_for(&call.name) {
                ToolKind::Read | ToolKind::List | ToolKind::Skill => counts.files_read += 1,
                ToolKind::Create | ToolKind::Edit | ToolKind::Delete => counts.files_changed += 1,
                ToolKind::Execute => counts.commands += 1,
                ToolKind::Search | ToolKind::MemorySearch | ToolKind::SearchTools => {
                    counts.searches += 1
                }
                ToolKind::WebSearch | ToolKind::WebFetch => counts.web += 1,
                ToolKind::SubAgent => counts.agents += 1,
                ToolKind::Other | ToolKind::UseTool | ToolKind::Ask => counts.other += 1,
            }
        }
        counts
    }

    fn any(&self) -> bool {
        self.files_read
            + self.files_changed
            + self.commands
            + self.searches
            + self.web
            + self.agents
            + self.other
            > 0
    }
}

/// One clause of the summary and how much it dominates the work. The summary
/// reads the dominant act first, then the next, so "Explored 6 files and ran
/// 2 commands." is what a research-and-run turn says even when the commands
/// happened first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Weight {
    Low,
    Medium,
    High,
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Build the one- or two-clause summary a Knowledge Work parent row shows.
pub fn summarize_tool_calls(calls: &[ToolCall]) -> String {
    let counts = WorkCounts::of(calls);
    if !counts.any() {
        return "No tools were run.".to_string();
    }
    let mut clauses: Vec<(Weight, String)> = Vec::new();
    if counts.files_read > 0 {
        clauses.push((
            Weight::High,
            format!("explored {}", plural(counts.files_read, "file")),
        ));
    }
    if counts.files_changed > 0 {
        clauses.push((
            Weight::High,
            format!("updated {}", plural(counts.files_changed, "file")),
        ));
    }
    if counts.commands > 0 {
        clauses.push((
            Weight::Medium,
            format!("ran {}", plural(counts.commands, "command")),
        ));
    }
    if counts.searches > 0 {
        clauses.push((
            Weight::Medium,
            if counts.searches == 1 {
                "searched the project".to_string()
            } else {
                format!("searched the project {} times", counts.searches)
            },
        ));
    }
    if counts.web > 0 {
        clauses.push((Weight::Low, format!("browsed {}", plural(counts.web, "page"))));
    }
    if counts.agents > 0 {
        clauses.push((
            Weight::Low,
            format!("delegated to {}", plural(counts.agents, "agent")),
        ));
    }
    if counts.other > 0 {
        clauses.push((Weight::Low, format!("used {}", plural(counts.other, "tool"))));
    }
    // Stable sort keeps the fixed order above among equal weights.
    clauses.sort_by(|a, b| b.0.cmp(&a.0));
    let mut parts: Vec<String> = clauses.into_iter().map(|(_, text)| text).collect();
    let text = match parts.len() {
        0 => "No tools were run.".to_string(),
        1 => parts.remove(0),
        2 => format!("{} and {}", parts[0], parts[1]),
        _ => {
            let extra = parts.len() - 2;
            format!(
                "{}, {}, and {} more",
                parts[0],
                parts[1],
                if extra == 1 {
                    "1 action".to_string()
                } else {
                    format!("{extra} actions")
                }
            )
        }
    };
    let mut chars = text.chars();
    let capitalized = match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    };
    format!("{capitalized}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_core::harness::ToolCallStatus;

    fn call(id: &str, name: &str) -> ToolCall {
        ToolCall {
            id: id.to_string(),
            name: name.to_string(),
            arguments: "{}".to_string(),
            status: ToolCallStatus::Finished,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        }
    }

    #[test]
    fn files_and_commands_read_as_a_sentence() {
        let mut calls = Vec::new();
        for index in 0..6 {
            calls.push(call(&format!("r{index}"), "read_file"));
        }
        calls.push(call("c1", "run_command"));
        calls.push(call("c2", "run_command"));
        assert_eq!(
            summarize_tool_calls(&calls),
            "Explored 6 files and ran 2 commands."
        );
    }

    #[test]
    fn a_single_file_is_singular_and_an_empty_run_says_so() {
        assert_eq!(
            summarize_tool_calls(&[call("r1", "read_file")]),
            "Explored 1 file."
        );
        assert_eq!(summarize_tool_calls(&[]), "No tools were run.");
    }

    #[test]
    fn edits_lead_with_updated() {
        let calls = vec![call("e1", "edit_file"), call("e2", "write_file")];
        assert_eq!(summarize_tool_calls(&calls), "Updated 2 files.");
    }
}
