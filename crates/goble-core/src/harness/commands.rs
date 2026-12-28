use crate::llm::LlmToolCall;
use crate::store::Store;
use anyhow::Result;

use super::credentials::expand_credential_refs;
use super::runner::{shell_line, split_command_line};
use super::CommandRunner;

/// The tool whose free-form command line is proposed for approval before it runs
/// (A6). The `git_*` tools are not gated: they take structured arguments, not a
/// command the user can edit.
pub(crate) const COMMAND_TOOL: &str = "run_command";

/// The command lines a `run_command` call proposes to the user.
///
/// The line is rendered as the pane's shell would run it, but any
/// `{{credential:<name>}}` placeholder is left unexpanded so a secret is never
/// shown in a proposal.
pub(crate) fn command_candidates(call: &LlmToolCall) -> Vec<String> {
    let command = call.arguments["command"].as_str().unwrap_or_default();
    let args: Vec<String> = call.arguments["args"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    shell_line(command, &args).into_iter().collect()
}

/// The exact shell line a `run_command` call executes, with the same quoting
/// [`command_candidates`] shows the user: the command followed by each argument
/// as the one word the model asked for. Empty for a call with no command, so a
/// task detail can fall back to its row title.
pub fn command_line(arguments: &serde_json::Value) -> String {
    let command = command_text(arguments);
    let args = command_args(arguments);
    shell_line(&command, &args).unwrap_or_default()
}

/// The command word or script a tool call carries. Harnesses spell the field
/// `command`, `cmd` or `script`; a bare string call is the line itself.
fn command_text(arguments: &serde_json::Value) -> String {
    if let Some(text) = arguments.as_str() {
        return text.trim().to_string();
    }
    for key in ["command", "cmd", "script"] {
        if let Some(text) = arguments
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            return text.to_string();
        }
    }
    String::new()
}

/// The arguments array a tool call carries, whichever spelling it used.
fn command_args(arguments: &serde_json::Value) -> Vec<String> {
    arguments
        .get("args")
        .or_else(|| arguments.get("arguments"))
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|value| value.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// The working directory a tool call names, when it overrides the pane's own.
pub fn command_workdir(arguments: &serde_json::Value) -> Option<String> {
    for key in [
        "workdir",
        "cwd",
        "working_dir",
        "workingDirectory",
        "directory",
    ] {
        if let Some(dir) = arguments
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|dir| !dir.is_empty() && *dir != ".")
        {
            return Some(dir.to_string());
        }
    }
    None
}

fn program_basename(program: &str) -> String {
    program
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(program)
        .to_ascii_lowercase()
}

fn is_shell_program(program: &str) -> bool {
    matches!(
        program_basename(program).as_str(),
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "pwsh" | "powershell" | "cmd"
    )
}

/// The script a shell wrapper (`sh -c '…'`, `bash -lc "…"`, `cmd /C …`,
/// `powershell -Command …`) runs, or `None` when the command is not a shell
/// wrapper.
fn unwrap_shell_words(words: &[String]) -> Option<String> {
    let mut index = 0usize;
    // Skip environment prefixes (`env FOO=bar sh -c …`).
    while index < words.len() {
        let word = &words[index];
        if word == "env" || word == "command" || word == "nohup" {
            index += 1;
            continue;
        }
        if word.contains('=') && !word.starts_with('-') && !word.starts_with('/') {
            index += 1;
            continue;
        }
        break;
    }
    let program = words.get(index)?;
    if !is_shell_program(program) {
        return None;
    }
    let base = program_basename(program);
    let args = &words[index + 1..];

    if base == "cmd" {
        // `cmd [/flags] /C|/K <command line>`. The rest of the words belong to
        // the command the prompt runs, so join them back with spaces.
        let mut position = 0usize;
        while position < args.len() {
            let arg = &args[position];
            if arg.eq_ignore_ascii_case("/c") || arg.eq_ignore_ascii_case("/k") {
                let script = args[position + 1..].join(" ");
                if !script.trim().is_empty() {
                    return Some(script.trim().to_string());
                }
                return None;
            }
            if arg.starts_with('/') || arg.starts_with('-') {
                position += 1;
                continue;
            }
            return None;
        }
        return None;
    }

    if base == "powershell" || base == "pwsh" {
        // PowerShell takes its script after `-Command`/`-c`; other flags may
        // have values (`-ExecutionPolicy Bypass`) that must not be mistaken
        // for the script.
        let mut position = 0usize;
        while position < args.len() {
            let arg = &args[position];
            let lower = arg.to_ascii_lowercase();
            if lower == "-command" || lower == "-c" {
                let script = args[position + 1..].join(" ");
                if !script.trim().is_empty() {
                    return Some(script.trim().to_string());
                }
                return None;
            }
            if lower == "-encodedcommand" || lower == "-e" || lower == "-ec" {
                return None;
            }
            if matches!(
                lower.as_str(),
                "-executionpolicy"
                    | "-windowstyle"
                    | "-workingdirectory"
                    | "-outputformat"
                    | "-inputformat"
                    | "-version"
                    | "-settingsfile"
                    | "-configurationname"
                    | "-commandwithargs"
            ) {
                position += 2;
                continue;
            }
            if arg.starts_with('-') || arg.starts_with('/') {
                position += 1;
                continue;
            }
            return None;
        }
        return None;
    }

    // POSIX shells: flags may be bundled (`-lc`), and `-c` takes the script.
    let mut position = 0usize;
    while position < args.len() {
        let arg = &args[position];
        if !arg.starts_with('-') {
            return None;
        }
        if arg.starts_with("--") {
            position += 1;
            continue;
        }
        let takes_script = arg.chars().skip(1).any(|flag| flag == 'c' || flag == 'C');
        if takes_script {
            let script = args.get(position + 1)?;
            if !script.trim().is_empty() {
                return Some(script.trim().to_string());
            }
            return None;
        }
        position += 1;
    }
    None
}

fn split_words(line: &str) -> Option<Vec<String>> {
    let (program, args) = split_command_line(line)?;
    let mut words = vec![program];
    words.extend(args);
    Some(words)
}

/// The command line a person should read for a tool call: the real command
/// and every argument it carries (so a target is never dropped), shell wrappers
/// unwrapped to the command actually run, and the call's working directory
/// named when one is supplied.
pub fn display_command_line(arguments: &serde_json::Value) -> String {
    let command = command_text(arguments);
    let args = command_args(arguments);
    let mut line = if command.is_empty() {
        // Some adapters put the whole argv in `args`; show what they carry
        // instead of a bare shell or an empty label.
        if args.is_empty() {
            String::new()
        } else if let Some(script) = unwrap_shell_words(&args) {
            script
        } else {
            args.join(" ")
        }
    } else {
        shell_line(&command, &args).unwrap_or_else(|| command.clone())
    };
    // Unwrap shell wrappers repeatedly, so `sh -c 'bash -c …'` still names the
    // real command instead of repeating `sh -c` on every row.
    for _ in 0..4 {
        let Some(words) = split_words(&line) else {
            break;
        };
        let Some(inner) = unwrap_shell_words(&words) else {
            break;
        };
        if inner == line {
            break;
        }
        line = inner;
    }
    if line.trim().is_empty() {
        return String::new();
    }
    match command_workdir(arguments) {
        Some(dir) => format!("{} (in {dir})", line.trim()),
        None => line.trim().to_string(),
    }
}

/// Whether `program` with `args` is an inspection command: it only reads,
/// searches or lists, and cannot change the workspace. Used both to classify
/// output exits and to keep a read-only pipeline from being treated as an
/// external mutation.
fn words_are_read_only(words: &[String]) -> bool {
    let mut index = 0usize;
    while index < words.len() {
        let word = &words[index];
        if word == "env" || word == "command" || word == "time" || word == "nohup" {
            index += 1;
            continue;
        }
        if word.contains('=') && !word.starts_with('-') && !word.starts_with('/') {
            index += 1;
            continue;
        }
        break;
    }
    let Some(program) = words.get(index) else {
        return false;
    };
    let program = program_basename(program);
    let args = &words[index + 1..];
    if is_shell_program(&program) {
        return unwrap_shell_words(&words[index..])
            .is_some_and(|script| command_is_read_only(&script));
    }
    match program.as_str() {
        "git" => {
            let mut position = 0usize;
            while position < args.len() && args[position].starts_with('-') {
                // `-C <path>` and `-c <key=value>` take a value.
                if matches!(
                    args[position].as_str(),
                    "-C" | "-c" | "--git-dir" | "--work-tree"
                ) {
                    position += 2;
                } else {
                    position += 1;
                }
            }
            let Some(subcommand) = args.get(position) else {
                return false;
            };
            match subcommand.as_str() {
                "status" | "diff" | "log" | "show" | "rev-parse" | "ls-files" | "ls-tree"
                | "describe" | "blame" | "shortlog" | "show-ref" | "for-each-ref" | "cat-file"
                | "grep" | "diff-tree" | "diff-files" | "diff-index" | "merge-base"
                | "name-rev" | "rev-list" | "count-objects" | "check-ignore" => true,
                "stash" => args
                    .get(position + 1)
                    .is_some_and(|arg| matches!(arg.as_str(), "list" | "show")),
                "branch" => args[position + 1..].iter().all(|arg| {
                    !matches!(
                        arg.as_str(),
                        "-d" | "-D"
                            | "-m"
                            | "-M"
                            | "-c"
                            | "-C"
                            | "--delete"
                            | "--move"
                            | "--copy"
                            | "--edit-description"
                            | "--set-upstream-to"
                            | "--unset-upstream"
                            | "-f"
                            | "--force"
                    ) && !arg.starts_with("--set-upstream")
                }),
                "remote" => {
                    args[position + 1..].is_empty()
                        || args[position + 1..]
                            .iter()
                            .all(|arg| matches!(arg.as_str(), "-v" | "--verbose"))
                }
                _ => false,
            }
        }
        "grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack" | "fd" | "locate" => true,
        "cat" | "head" | "tail" | "less" | "more" | "wc" | "stat" | "file" | "ls" | "dir"
        | "tree" | "pwd" | "which" | "whereis" | "type" | "readlink" | "realpath" | "basename"
        | "dirname" | "cut" | "sort" | "uniq" | "tr" | "nl" | "od" | "hexdump" | "xxd" | "du"
        | "df" | "md5sum" | "shasum" | "sha256sum" | "diff" | "cmp" | "comm" | "join" | "paste"
        | "fold" | "column" | "jq" | "echo" | "printf" | "test" | "true" => true,
        "sed" => !args
            .iter()
            .any(|arg| arg.starts_with("-i") || arg == "--in-place"),
        "find" => args.iter().all(|arg| {
            !matches!(
                arg.as_str(),
                "-delete"
                    | "-exec"
                    | "-execdir"
                    | "-ok"
                    | "-okdir"
                    | "-fprint"
                    | "-fprintf"
                    | "-fls"
            )
        }),
        _ => false,
    }
}

/// Whether a shell line is read-only inspection: every command in a pipeline or
/// chained command only reads, searches or lists, and no output is redirected
/// into a file. Shell wrappers (`sh -c …`) are inspected by their script.
pub fn command_is_read_only(line: &str) -> bool {
    let line = line.trim();
    if line.is_empty() {
        return false;
    }
    if line.contains('`') || line.contains("$(") {
        return false;
    }
    // Split into simple commands on shell composition operators outside quotes.
    let mut segments: Vec<Vec<String>> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    let flush_word = |words: &mut Vec<String>, current: &mut String| {
        if !current.is_empty() {
            words.push(std::mem::take(current));
        }
    };
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if q == '"' && ch == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                }
                '#' if current.is_empty() && words.is_empty() => {
                    // A trailing shell comment ends the line.
                    break;
                }
                '|' | '&' | ';' | '\n' => {
                    flush_word(&mut words, &mut current);
                    if ch == '&' && chars.peek() == Some(&'&') {
                        chars.next();
                    } else if ch == '|' && chars.peek() == Some(&'|') {
                        chars.next();
                    } else if ch == '&' {
                        // Backgrounding is a write/lifecycle action, not inspect.
                        return false;
                    }
                    if !words.is_empty() {
                        segments.push(std::mem::take(&mut words));
                    }
                }
                '>' => {
                    // An output redirect writes a file; `/dev/null` is a sink
                    // inspection commands legitimately silence.
                    flush_word(&mut words, &mut current);
                    let mut target = String::new();
                    if chars.peek() == Some(&'>') {
                        chars.next();
                    }
                    while let Some(next) = chars.peek().copied() {
                        if next.is_whitespace() {
                            break;
                        }
                        target.push(next);
                        chars.next();
                    }
                    if !matches!(target.as_str(), "/dev/null" | "&1" | "&2") {
                        return false;
                    }
                }
                '<' => {
                    flush_word(&mut words, &mut current);
                    // Skip the input-file word; reading one is read-only.
                    while let Some(next) = chars.peek().copied() {
                        if next.is_whitespace() {
                            break;
                        }
                        chars.next();
                    }
                }
                ' ' | '\t' | '\r' => flush_word(&mut words, &mut current),
                '(' | ')' | '{' | '}' => {
                    flush_word(&mut words, &mut current);
                }
                _ => current.push(ch),
            },
        }
    }
    if quote.is_some() {
        return false;
    }
    flush_word(&mut words, &mut current);
    if !words.is_empty() {
        segments.push(words);
    }
    if segments.is_empty() {
        return false;
    }
    segments.iter().all(|words| words_are_read_only(words))
}

/// Whether an exit status from `command` is an inspection answer rather than a
/// failure. Search tools exit 1 when nothing matched and `diff`/`git diff
/// --exit-code` exit 1 when differences exist; a read-only command must not
/// turn the tool chain red for that answer.
pub fn read_only_exit_is_success(command: &str, exit_code: Option<i32>) -> bool {
    exit_code == Some(1) && command_is_read_only(command)
}

/// Run one approved command line verbatim through the harness's runner.
///
/// The approved text is the shell line the user saw; credential placeholders are
/// expanded here, at execution time, so they still never reach the transcript.
pub(crate) async fn run_approved_command(
    store: &Store,
    runner: &dyn CommandRunner,
    line: &str,
) -> Result<String> {
    let line = expand_credential_refs(store, line)?;
    runner.run_line(&line).await
}

pub(super) async fn run_command(
    store: &Store,
    runner: &dyn CommandRunner,
    args: &serde_json::Value,
) -> Result<String> {
    let command = expand_credential_refs(store, args["command"].as_str().unwrap_or_default())?;
    let cmd_args: Vec<String> = args["args"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let cmd_args = cmd_args
        .iter()
        .map(|a| expand_credential_refs(store, a))
        .collect::<Result<Vec<_>>>()?;
    // The call already passed the selected mode's approval policy, so it runs
    // as the exact shell line the turn decided on. `run_line` keeps the
    // historical allow-list out of the way for an approved/modelled command;
    // the policy above is the gate, not a static command list.
    let line = shell_line(&command, &cmd_args)
        .ok_or_else(|| anyhow::anyhow!("the command line is empty"))?;
    runner.run_line(&line).await
}
