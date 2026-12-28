/// The web URL schemes the app is willing to hand to the OS opener. A link
/// that arrived in a transcript is untrusted input, so only these two are
/// accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WebScheme {
    Http,
    Https,
}

/// The scheme of `url` when it is a well-formed `http`/`https` URL carrying a
/// non-empty host; `None` for every other scheme (`file:`, `javascript:`,
/// `data:`, …) and for anything unparseable.
pub(crate) fn web_scheme(url: &str) -> Option<WebScheme> {
    let (scheme, rest) = url.split_once(':')?;
    let scheme = if scheme.eq_ignore_ascii_case("http") {
        WebScheme::Http
    } else if scheme.eq_ignore_ascii_case("https") {
        WebScheme::Https
    } else {
        return None;
    };
    // A web URL carries an authority; reject `http:`/`https:` with no host.
    let host = rest.strip_prefix("//")?;
    let host = host.split(['/', '?', '#']).next().unwrap_or("");
    (!host.is_empty()).then_some(scheme)
}

/// Open a transcript link through the platform opener, but only after the
/// scheme guard: a non-http(s) URL is refused before the opener is reached, so
/// an arbitrary string can never become an OS launch.
pub(crate) fn open_external_url(url: &str) -> Result<(), String> {
    open_external_url_with(url, &platform_open_external)
}

/// The guarded opener with the platform launcher injected, so the guard is
/// testable without starting a browser.
pub(crate) fn open_external_url_with(
    url: &str,
    launch: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    if web_scheme(url).is_none() {
        return Err(format!("refusing to open non-http(s) URL: {url}"));
    }
    launch(url)
}

/// Hand a local path to the platform opener as one argument, never through a
/// shell. A path is not a URL and does not pass the web-scheme guard: it is
/// opened only because the user pressed a control that names that file.
pub(crate) fn open_local_path(path: &str) -> Result<(), String> {
    platform_open_external(path)
}

/// Hand `url` to the OS opener as a single argument (never through a shell).
#[cfg(target_os = "macos")]
pub(crate) fn platform_open_external(url: &str) -> Result<(), String> {
    let child = std::process::Command::new("open")
        .arg(url)
        .spawn()
        .map_err(|e| format!("could not launch `open`: {e}"))?;
    goble_ui::platform::reap_child(child);
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn platform_open_external(url: &str) -> Result<(), String> {
    let child = std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map_err(|e| format!("could not launch `xdg-open`: {e}"))?;
    goble_ui::platform::reap_child(child);
    Ok(())
}

#[cfg(target_os = "windows")]
pub(crate) fn platform_open_external(url: &str) -> Result<(), String> {
    // `explorer` opens an http(s) URL in the default browser; it is launched
    // directly, without an intermediate shell.
    let child = std::process::Command::new("explorer")
        .arg(url)
        .spawn()
        .map_err(|e| format!("could not launch `explorer`: {e}"))?;
    goble_ui::platform::reap_child(child);
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) fn platform_open_external(url: &str) -> Result<(), String> {
    Err(format!("no external opener on this platform: {url}"))
}

/// One program + fixed arguments used to open the OS notification preference
/// page. Kept separate from spawning so every platform's command construction
/// is unit-testable on the Linux host too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SettingsLauncher {
    pub program: &'static str,
    pub args: Vec<String>,
}

/// macOS notification preference pane (System Settings extension).
#[allow(dead_code)]
pub(crate) fn macos_notification_settings_command() -> SettingsLauncher {
    SettingsLauncher {
        program: "open",
        args: vec![
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension".to_string(),
        ],
    }
}

/// Linux notification settings candidates, first available wins: GNOME, then
/// KDE Plasma 5 and KDE Plasma 6.
#[allow(dead_code)]
pub(crate) fn linux_notification_settings_commands() -> Vec<SettingsLauncher> {
    vec![
        SettingsLauncher {
            program: "gnome-control-center",
            args: vec!["notifications".to_string()],
        },
        SettingsLauncher {
            program: "systemsettings5",
            args: vec!["kcm_notifications".to_string()],
        },
        SettingsLauncher {
            program: "systemsettings",
            args: vec!["kcm_notifications".to_string()],
        },
    ]
}

/// Windows Settings deep link for notification preferences.
#[allow(dead_code)]
pub(crate) fn windows_notification_settings_command() -> SettingsLauncher {
    SettingsLauncher {
        program: "explorer",
        args: vec!["ms-settings:notifications".to_string()],
    }
}

fn spawn_settings_command(command: &SettingsLauncher) -> Result<(), String> {
    let child = std::process::Command::new(command.program)
        .args(&command.args)
        .spawn()
        .map_err(|e| format!("could not launch `{}`: {e}", command.program))?;
    goble_ui::platform::reap_child(child);
    Ok(())
}

/// Open the operating system's notification preferences page from Settings →
/// Application. Each platform is launched directly with fixed arguments, never
/// through a shell.
pub(crate) fn open_system_notification_settings() -> Result<(), String> {
    platform_open_notification_settings()
}

#[cfg(target_os = "macos")]
fn platform_open_notification_settings() -> Result<(), String> {
    spawn_settings_command(&macos_notification_settings_command())
}

#[cfg(target_os = "linux")]
fn platform_open_notification_settings() -> Result<(), String> {
    for command in linux_notification_settings_commands() {
        if spawn_settings_command(&command).is_ok() {
            return Ok(());
        }
    }
    Err("no system settings application was found on PATH".to_string())
}

#[cfg(target_os = "windows")]
fn platform_open_notification_settings() -> Result<(), String> {
    spawn_settings_command(&windows_notification_settings_command())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform_open_notification_settings() -> Result<(), String> {
    Err("no system notification settings page on this platform".to_string())
}

#[cfg(test)]
mod notification_settings_tests {
    use super::*;

    #[test]
    fn macos_notification_settings_uses_the_notifications_extension_url() {
        let command = macos_notification_settings_command();
        assert_eq!(command.program, "open");
        assert_eq!(
            command.args,
            vec!["x-apple.systempreferences:com.apple.Notifications-Settings.extension"]
        );
    }

    #[test]
    fn linux_notification_settings_tries_gnome_then_kde5_then_kde6() {
        let commands = linux_notification_settings_commands();
        assert_eq!(commands.len(), 3);
        assert_eq!(commands[0].program, "gnome-control-center");
        assert_eq!(commands[0].args, vec!["notifications"]);
        assert_eq!(commands[1].program, "systemsettings5");
        assert_eq!(commands[1].args, vec!["kcm_notifications"]);
        assert_eq!(commands[2].program, "systemsettings");
        assert_eq!(commands[2].args, vec!["kcm_notifications"]);
    }

    #[test]
    fn windows_notification_settings_opens_the_notifications_deep_link() {
        let command = windows_notification_settings_command();
        assert_eq!(command.program, "explorer");
        assert_eq!(command.args, vec!["ms-settings:notifications"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_notification_settings_command_is_spawned_directly_with_fixed_arguments() {
        use std::os::unix::fs::PermissionsExt as _;
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir().expect("temp dir");
        let log = dir.path().join("settings-args.log");
        let program = dir.path().join("fake-settings");
        std::fs::write(
            &program,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", log.display()),
        )
        .expect("write fake settings program");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake settings program");
        let program: &'static str =
            Box::leak(program.to_string_lossy().into_owned().into_boxed_str());
        let command = SettingsLauncher {
            program,
            args: vec!["notifications".to_string()],
        };
        spawn_settings_command(&command).expect("spawn fake settings program");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !log.is_file() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let written = std::fs::read_to_string(&log).expect("settings args log");
        assert_eq!(written.trim(), "notifications");
    }
}
