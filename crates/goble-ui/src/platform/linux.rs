//! Linux platform hooks for goble-ui.
//!
//! Text metrics are the fallback heuristics. The native file and directory
//! choosers use the xdg-desktop-portal through `rfd` when the desktop portal is
//! reachable, then fall back to the GTK-free `zenity` and `kdialog` command
//! dialogs. No GTK development library is linked into the default build.

pub use super::fallback::*;

/// Which Linux chooser a request will use, in preference order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinuxBackend {
    /// xdg-desktop-portal FileChooser via `rfd`.
    Portal,
    /// `zenity --file-selection` (GTK-free from this crate's point of view: it
    /// is an optional runtime command, never a build-time link dependency).
    Zenity,
    /// KDE's `kdialog` command dialog.
    Kdialog,
}

impl LinuxBackend {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Portal => "xdg-desktop-portal",
            Self::Zenity => "zenity",
            Self::Kdialog => "kdialog",
        }
    }
}

/// The machine facts the Linux backend lookup consults. Tests implement this
/// with fake portal/command state.
pub(crate) trait LinuxPickerEnv {
    fn portal_available(&self) -> bool;
    fn command_exists(&self, program: &str) -> bool;
}

struct SystemEnv;

impl LinuxPickerEnv for SystemEnv {
    fn portal_available(&self) -> bool {
        session_portal_available()
    }

    fn command_exists(&self, program: &str) -> bool {
        // zenity/kdialog are GUI dialogs: with no display server they can only
        // fail, so a headless box reports no backend honestly instead of
        // offering a chooser that would never appear.
        graphical_session_available() && command_exists_on_path(program)
    }
}

fn graphical_session_available() -> bool {
    let set = |name: &str| {
        std::env::var_os(name)
            .map(|value| !value.is_empty())
            .unwrap_or(false)
    };
    set("DISPLAY") || set("WAYLAND_DISPLAY")
}

/// Every usable backend in preference order.
pub(crate) fn backend_chain(env: &dyn LinuxPickerEnv) -> Vec<LinuxBackend> {
    let mut chain = Vec::new();
    if env.portal_available() {
        chain.push(LinuxBackend::Portal);
    }
    if env.command_exists("zenity") {
        chain.push(LinuxBackend::Zenity);
    }
    if env.command_exists("kdialog") {
        chain.push(LinuxBackend::Kdialog);
    }
    chain
}

/// The first backend that would handle a request, or `None` on a headless box
/// with no portal and neither command dialog installed.
pub(crate) fn selected_backend(env: &dyn LinuxPickerEnv) -> Option<LinuxBackend> {
    backend_chain(env).into_iter().next()
}

/// Check that the session bus owns `org.freedesktop.portal.Desktop`. This is
/// the honest portal availability probe: a compiled `rfd` alone does not mean
/// a desktop portal is running (headless CI has no session bus).
fn session_portal_available() -> bool {
    let Ok(connection) = zbus::blocking::Connection::session() else {
        return false;
    };
    let owner = "org.freedesktop.portal.Desktop";
    let Ok(reply) = connection.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &owner,
    ) else {
        return false;
    };
    reply.body().deserialize::<bool>().unwrap_or(false)
}

fn command_exists_on_path(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(program);
        std::fs::metadata(&candidate)
            .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    })
}

pub(crate) fn os_pick(request: PickRequest) -> PickOutcome {
    let env = SystemEnv;
    pick_with(request, &env, portal_pick, &SystemCommandRunner)
}

pub(crate) fn os_picker_available() -> bool {
    selected_backend(&SystemEnv).is_some()
}

pub(crate) fn os_picker_backend() -> &'static str {
    selected_backend(&SystemEnv)
        .map(LinuxBackend::name)
        .unwrap_or("none")
}

/// The portal chooser (`rfd`, whose xdg-portal backend uses the desktop's
/// FileChooser portal). Cancellation returns `Cancelled`; a portal error makes
/// `rfd` try zenity itself and otherwise answer `None`.
fn portal_pick(request: PickRequest) -> PickOutcome {
    let mut dialog = rfd::FileDialog::new();
    let picked = match request {
        PickRequest::Directory => dialog
            .set_title("Choose folder")
            .pick_folder()
            .map(|path| vec![path]),
        PickRequest::Files { multiple } => {
            dialog = dialog.set_title(if multiple {
                "Choose files"
            } else {
                "Choose a file"
            });
            if multiple {
                dialog.pick_files()
            } else {
                dialog.pick_file().map(|path| vec![path])
            }
        }
        PickRequest::Images { multiple } => {
            dialog = dialog
                .set_title(if multiple {
                    "Choose images"
                } else {
                    "Choose an image"
                })
                .add_filter("Images", IMAGE_EXTENSIONS);
            if multiple {
                dialog.pick_files()
            } else {
                dialog.pick_file().map(|path| vec![path])
            }
        }
    };
    super::picker::path_bufs_to_outcome(picked)
}

/// One command-dialog result, so tests can fake the process boundary.
pub(crate) struct CommandOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    #[allow(dead_code)]
    pub stderr: String,
}

pub(crate) trait CommandRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput, String>;
}

struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput, String> {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .map_err(|error| format!("{program}: {error}"))?;
        Ok(CommandOutput {
            success: output.status.success(),
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

/// Run `request` through the backend fallback chain. A portal failure falls
/// through to zenity/kdialog; a command spawn/exit failure falls through to the
/// next command; a user cancel stops immediately (never a second dialog).
pub(crate) fn pick_with<F>(
    request: PickRequest,
    env: &dyn LinuxPickerEnv,
    portal_pick: F,
    runner: &dyn CommandRunner,
) -> PickOutcome
where
    F: FnOnce(PickRequest) -> PickOutcome,
{
    let mut portal_pick = Some(portal_pick);
    for backend in backend_chain(env) {
        let outcome = match backend {
            LinuxBackend::Portal => match portal_pick.take() {
                Some(pick) => pick(request),
                None => PickOutcome::Unavailable,
            },
            LinuxBackend::Zenity | LinuxBackend::Kdialog => {
                run_command_backend(backend, request, runner)
            }
        };
        match outcome {
            PickOutcome::Picked(_) | PickOutcome::Cancelled => return outcome,
            PickOutcome::Unavailable => continue,
        }
    }
    PickOutcome::Unavailable
}

fn image_patterns() -> String {
    IMAGE_EXTENSIONS
        .iter()
        .map(|extension| format!("*.{extension}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn zenity_args(request: PickRequest) -> Vec<String> {
    let mut args = vec!["--no-markup".to_string(), "--file-selection".to_string()];
    if request.is_directory() {
        args.push("--directory".to_string());
    }
    if request.is_images() {
        args.push("--file-filter".to_string());
        args.push(format!("Images | {}", image_patterns()));
    }
    if request.multiple() {
        args.push("--multiple".to_string());
        args.push("--separator=|".to_string());
    }
    args
}

fn kdialog_args(request: PickRequest) -> Vec<String> {
    match request {
        PickRequest::Directory => vec!["--getexistingdirectory".to_string(), ".".to_string()],
        PickRequest::Files { multiple } | PickRequest::Images { multiple } => {
            let filter = if request.is_images() {
                format!("Images ({})", image_patterns())
            } else {
                "All files (*)".to_string()
            };
            let mut args = vec!["--getopenfilename".to_string(), ".".to_string(), filter];
            if multiple {
                args.push("--multiple".to_string());
                args.push("--separate-output".to_string());
            }
            args
        }
    }
}

fn run_command_backend(
    backend: LinuxBackend,
    request: PickRequest,
    runner: &dyn CommandRunner,
) -> PickOutcome {
    let (program, args) = match backend {
        LinuxBackend::Zenity => ("zenity", zenity_args(request)),
        LinuxBackend::Kdialog => ("kdialog", kdialog_args(request)),
        LinuxBackend::Portal => return PickOutcome::Unavailable,
    };
    let output = match runner.run(program, &args) {
        Ok(output) => output,
        Err(_) => return PickOutcome::Unavailable,
    };
    // Both zenity and kdialog exit 1 when the user cancels; that is a real
    // answer, not a backend failure, so the fallback chain stops there.
    if output.code == Some(1) {
        return PickOutcome::Cancelled;
    }
    if !output.success {
        return PickOutcome::Unavailable;
    }
    let stdout = output.stdout.trim();
    if stdout.is_empty() {
        return PickOutcome::Cancelled;
    }
    let paths: Vec<String> = if request.multiple() {
        stdout
            .split(['\n', '|'])
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        vec![stdout.to_string()]
    };
    if paths.is_empty() {
        PickOutcome::Cancelled
    } else {
        PickOutcome::Picked(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct FakeEnv {
        portal: bool,
        commands: Vec<&'static str>,
    }

    impl FakeEnv {
        fn new(portal: bool, commands: &[&'static str]) -> Self {
            Self {
                portal,
                commands: commands.to_vec(),
            }
        }
    }

    impl LinuxPickerEnv for FakeEnv {
        fn portal_available(&self) -> bool {
            self.portal
        }

        fn command_exists(&self, program: &str) -> bool {
            self.commands.iter().any(|command| *command == program)
        }
    }

    struct FakeRunner {
        results: RefCell<VecDeque<Result<CommandOutput, String>>>,
        calls: RefCell<Vec<(String, Vec<String>)>>,
    }

    impl FakeRunner {
        fn new(results: Vec<Result<CommandOutput, String>>) -> Self {
            Self {
                results: RefCell::new(results.into()),
                calls: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<(String, Vec<String>)> {
            self.calls.borrow().clone()
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput, String> {
            self.calls
                .borrow_mut()
                .push((program.to_string(), args.to_vec()));
            self.results
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err("no fake command result queued".to_string()))
        }
    }

    fn ok(stdout: &str) -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            success: true,
            code: Some(0),
            stdout: stdout.to_string(),
            stderr: String::new(),
        })
    }

    fn cancel() -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            success: false,
            code: Some(1),
            stdout: String::new(),
            stderr: "cancelled".to_string(),
        })
    }

    fn failed() -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            success: false,
            code: Some(2),
            stdout: String::new(),
            stderr: "failed".to_string(),
        })
    }

    #[test]
    fn backend_lookup_prefers_portal_then_zenity_then_kdialog() {
        let all = FakeEnv::new(true, &["zenity", "kdialog"]);
        assert_eq!(
            backend_chain(&all),
            vec![
                LinuxBackend::Portal,
                LinuxBackend::Zenity,
                LinuxBackend::Kdialog
            ]
        );
        assert_eq!(selected_backend(&all), Some(LinuxBackend::Portal));

        let zenity = FakeEnv::new(false, &["kdialog", "zenity"]);
        assert_eq!(
            backend_chain(&zenity),
            vec![LinuxBackend::Zenity, LinuxBackend::Kdialog],
            "without a portal, zenity is preferred over kdialog"
        );

        let kdialog = FakeEnv::new(false, &["kdialog"]);
        assert_eq!(selected_backend(&kdialog), Some(LinuxBackend::Kdialog));

        let headless = FakeEnv::new(false, &[]);
        assert!(backend_chain(&headless).is_empty());
        assert_eq!(selected_backend(&headless), None);
    }

    #[test]
    fn headless_linux_is_unavailable_without_touching_any_backend() {
        let env = FakeEnv::new(false, &[]);
        let runner = FakeRunner::new(Vec::new());
        let outcome = pick_with(
            PickRequest::Files { multiple: true },
            &env,
            |_| panic!("the portal must not be called when unavailable"),
            &runner,
        );
        assert_eq!(outcome, PickOutcome::Unavailable);
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn zenity_images_are_filtered_and_multi_select_parses_each_path() {
        let env = FakeEnv::new(false, &["zenity"]);
        let runner = FakeRunner::new(vec![ok("/tmp/flower.png|/tmp/portrait.jpg\n")]);
        let outcome = pick_with(
            PickRequest::Images { multiple: true },
            &env,
            |_| panic!("portal is not available"),
            &runner,
        );
        assert_eq!(
            outcome,
            PickOutcome::Picked(vec![
                "/tmp/flower.png".to_string(),
                "/tmp/portrait.jpg".to_string()
            ])
        );
        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "zenity");
        let args = &calls[0].1;
        assert!(args.iter().any(|arg| arg == "--file-selection"));
        assert!(args.iter().any(|arg| arg == "--multiple"));
        assert!(args.iter().any(|arg| arg == "--separator=|"));
        let filter_index = args
            .iter()
            .position(|arg| arg == "--file-filter")
            .expect("image filter flag");
        let filter = &args[filter_index + 1];
        for extension in ["*.png", "*.jpg", "*.jpeg", "*.webp", "*.heic"] {
            assert!(filter.contains(extension), "{filter} includes {extension}");
        }
        assert!(!args.iter().any(|arg| arg == "--directory"));
    }

    #[test]
    fn zenity_single_directory_is_modal_directory_and_cancel_stops_fallback() {
        let env = FakeEnv::new(false, &["zenity", "kdialog"]);
        let runner = FakeRunner::new(vec![cancel(), ok("/tmp/should-not-be-used")]);
        let outcome = pick_with(
            PickRequest::Directory,
            &env,
            |_| PickOutcome::Cancelled,
            &runner,
        );
        assert_eq!(outcome, PickOutcome::Cancelled);
        let calls = runner.calls();
        assert_eq!(calls.len(), 1, "cancel never opens a second dialog");
        assert_eq!(calls[0].0, "zenity");
        assert!(calls[0].1.iter().any(|arg| arg == "--directory"));
        assert!(!calls[0].1.iter().any(|arg| arg == "--multiple"));
    }

    #[test]
    fn kdialog_is_used_for_images_and_folders_when_zenity_is_missing() {
        let env = FakeEnv::new(false, &["kdialog"]);
        let runner = FakeRunner::new(vec![
            ok("/tmp/one.png\n/tmp/two.png\n"),
            ok("/tmp/project\n"),
        ]);
        let picked = pick_with(
            PickRequest::Images { multiple: true },
            &env,
            |_| PickOutcome::Unavailable,
            &runner,
        );
        assert_eq!(
            picked,
            PickOutcome::Picked(vec!["/tmp/one.png".to_string(), "/tmp/two.png".to_string()])
        );
        let folder = pick_with(
            PickRequest::Directory,
            &env,
            |_| PickOutcome::Unavailable,
            &runner,
        );
        assert_eq!(
            folder,
            PickOutcome::Picked(vec!["/tmp/project".to_string()])
        );
        let calls = runner.calls();
        assert_eq!(calls[0].0, "kdialog");
        assert!(calls[0].1.iter().any(|arg| arg == "--getopenfilename"));
        assert!(calls[0].1.iter().any(|arg| arg == "--multiple"));
        assert!(calls[0].1.iter().any(|arg| arg == "--separate-output"));
        assert!(calls[0]
            .1
            .iter()
            .any(|arg| arg.contains("Images (") && arg.contains("*.png")));
        assert_eq!(calls[1].0, "kdialog");
        assert!(calls[1].1.iter().any(|arg| arg == "--getexistingdirectory"));
    }

    #[test]
    fn a_failed_zenity_spawn_falls_back_to_kdialog_but_a_cancel_does_not() {
        let env = FakeEnv::new(false, &["zenity", "kdialog"]);
        let runner = FakeRunner::new(vec![
            Err("zenity: not found".to_string()),
            ok("/tmp/from-kdialog.txt"),
        ]);
        let outcome = pick_with(
            PickRequest::Files { multiple: true },
            &env,
            |_| PickOutcome::Unavailable,
            &runner,
        );
        assert_eq!(
            outcome,
            PickOutcome::Picked(vec!["/tmp/from-kdialog.txt".to_string()])
        );
        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "zenity");
        assert_eq!(calls[1].0, "kdialog");

        let cancel_runner = FakeRunner::new(vec![cancel(), ok("/tmp/unused")]);
        let cancelled = pick_with(
            PickRequest::Files { multiple: true },
            &env,
            |_| PickOutcome::Unavailable,
            &cancel_runner,
        );
        assert_eq!(cancelled, PickOutcome::Cancelled);
        assert_eq!(cancel_runner.calls().len(), 1);
    }

    #[test]
    fn a_failing_command_chain_reports_unavailable() {
        let env = FakeEnv::new(false, &["zenity", "kdialog"]);
        let runner = FakeRunner::new(vec![failed(), Err("kdialog missing".to_string())]);
        let outcome = pick_with(
            PickRequest::Files { multiple: false },
            &env,
            |_| PickOutcome::Unavailable,
            &runner,
        );
        assert_eq!(outcome, PickOutcome::Unavailable);
    }

    #[test]
    fn portal_cancel_is_final_and_portal_failure_falls_back() {
        let env = FakeEnv::new(true, &["zenity"]);
        let runner = FakeRunner::new(vec![ok("/tmp/fallback.png")]);

        let cancelled = pick_with(
            PickRequest::Images { multiple: true },
            &env,
            |request| {
                assert_eq!(request, PickRequest::Images { multiple: true });
                PickOutcome::Cancelled
            },
            &runner,
        );
        assert_eq!(cancelled, PickOutcome::Cancelled);
        assert!(runner.calls().is_empty(), "portal cancel never falls back");

        let picked = pick_with(
            PickRequest::Images { multiple: true },
            &env,
            |_| PickOutcome::Unavailable,
            &runner,
        );
        assert_eq!(
            picked,
            PickOutcome::Picked(vec!["/tmp/fallback.png".to_string()])
        );
        assert_eq!(runner.calls()[0].0, "zenity");
    }
}
