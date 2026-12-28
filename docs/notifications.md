# Agent notifications and sounds

Settings → **Notifications** (the legacy `Updates` settings category) controls the
real operating-system notification and sound backend for agent events.

## Settings

| Control | Config key | Default | Backend effect |
| --- | --- | --- | --- |
| Enable notifications for agent | `app.agent_notifications` | **on** | Gates all OS notification banners. Off still allows sounds if the sound switch is on. |
| Enable sounds for agent | `app.agent_sounds` | **off** | Gates notification sound playback independently of the banner switch. Off is silent even when notifications are on. |
| Volume | `app.agent_sound_volume` | **100** | 0–100 output volume for the played sound; passed to the native player as a per-play volume argument. `0` is silent and does not spawn a player. |
| Notification settings / Open System Preferences | — | — | Opens the OS notification preference page (macOS `x-apple.systempreferences:com.apple.Notifications-Settings.extension`; Linux `gnome-control-center notifications`, `systemsettings5 kcm_notifications`, `systemsettings kcm_notifications`; Windows `explorer ms-settings:notifications`). |

Every toggle and the slider write `config.toml` immediately through the settings
document op path (`ConfigOp::set`), preserving comments and unknown keys, and
are read back on reload/startup. There are no "not wired" placeholder rows: the
real switches drive the backend end-to-end.

## Triggers, focus and throttling

OS alerts are driven from the same event-derived Inbox items that feed the in-app
announcements (`UiState::push_inbox`):

- **Action needed** (`NotificationKind::ActionNeeded`): command approval,
  `ask_user` question, failed sub-agent.
- **Turn finished** (`NotificationKind::TurnFinished`): successful turn finish
  and background sub-agent completion.
- **Turn failed** (`NotificationKind::TurnFailed`): failed turn / error report.

Rules:

- A duplicate Inbox report (same id, or an unacknowledged item of the same kind
  and conversation) is rejected before dispatch; `chat:error` followed by
  `chat:turn_finished` for the same failed turn alerts once.
- The event is suppressed when the app window is **focused** and that
  conversation is **visible** (active pane, selected conversation, or the open
  side-panel Agent tab). A focused app still alerts for a *different*
  conversation; an unfocused app alerts even for the active conversation.
- Throttle is keyed by **event + conversation** (10 s window). A different event
  kind or a different conversation is allowed immediately. Exact duplicate text
  is additionally deduplicated for 30 s. Skipped/disabled/focused events do not
  consume the throttle window.
- Notification title is the event title (e.g. `Command needs approval`,
  `Agent turn finished`), the body is `<conversation> — <detail>`, the app name
  is `Goble`, and the OS group/stack tag is `goble-conversation-<conversation>`.
- A click on the notification queues the conversation id; the frame loop opens
  and focuses that conversation and asks the window to activate.

## Platform commands and honest limitations

The production backend is `CommandBackend` (see `apps/desktop/src/notifications.rs`).
It returns `DeliveryResult::Unsupported(reason)` or `DeliveryResult::Failed(reason)`
when the platform/tool/session is missing; only a real command start/success is
reported as `Delivered`. Nothing pretends a toast was sent.

### Linux (freedesktop / `notify-send`)

Notification:

```
notify-send --app-name=Goble --icon=<dialog-information|dialog-warning|dialog-error> \
  --hint=string:x-dunst-stack-tag:goble-conversation-<id> \
  --hint=string:goble-conversation:<id> \
  --hint=string:desktop-entry:goble \
  --action=default=Open --wait -- <title> <body>
```

The `--wait` process stays alive to catch the clicked default action; its action
name on stdout (`default`) queues the conversation to open. Requires a session
bus/notification daemon; missing `notify-send` is `Unsupported`, a daemon/DBus
failure is `Failed` with stderr. This is genuine `notify-send`/freedesktop
delivery, not an in-app toast.

Sound (first available player wins, tried in order):

| Player | Volume argument | Scale |
| --- | --- | --- |
| `paplay` | `--volume=<n>` | 0–65536 linear (`42%` → `27525`) |
| `pw-play` | `--volume=<f>` | 0.00–1.00 (`42%` → `0.42`) |
| `canberra-gtk-play` | `--volume=<dB>` | dB (`100%` → `0.00`, `42%` → `-7.53`) |
| `mpv` | `--volume=<n>` | 0–100 |
| `ffplay` | `-volume <n>` | 0–100 |
| `aplay` | *(none)* | graceful fallback: plays at system volume and logs a warning |

The sound file prefers the freedesktop sound theme
`/usr/share/sounds/freedesktop/stereo/complete.oga` (then `message.oga`,
`info.oga`, `bell.oga`) when present, otherwise a bundled chime WAV written to
`$TMPDIR/goble/agent-notification.wav`. `GOBLE_AGENT_SOUND_FILE=<path>`
overrides the file for tests/packagers; a missing override is an error rather
than a silent fallback. With no player on `PATH` the result is
`Unsupported`; a player that fails is `Failed` (the backend tries the next
candidate before giving up).

### macOS (`UNUserNotificationCenter` + `afplay`)

- Notification: `UNUserNotificationCenter` via the `UserNotifications` framework.
  Registers a delegate that (a) presents banners while the app is foregrounded
  for non-visible conversations and (b) on notification response reads
  `userInfo["conversation_id"]` and queues the conversation. Content carries
  `title`, `subtitle` (conversation subject), `body`, and
  `threadIdentifier = goble-conversation-<id>` for per-conversation grouping.
  Authorization (`alert | badge`) is requested once. Delivery requires the main
  thread; non-main-thread calls honestly return `Unsupported`. As with any
  `UNUserNotificationCenter` app, the user must allow notifications in System
  Settings and the bundled app identity (`Goble`) supplies the app name.
- Sound: `afplay -v <0.00–1.00> <file>` (`-v` is logarithmic, as Apple defines
  it), preferring `/System/Library/Sounds/Glass.aiff`, `Ping.aiff`,
  `Tink.aiff`, otherwise the bundled WAV. Missing `afplay` is `Unsupported`.
  The notification payload (title/subtitle/body/thread identifier/conversation
  id/request identifier) and the `afplay` argument vector are built by the
  cross-platform `mac_scripts` helpers so they have unit tests on Linux; the
  actual `UNUserNotificationCenter` calls run only on macOS.

### Runtime requirements and fallbacks (all platforms)

- `sound_file()` first honours `GOBLE_AGENT_SOUND_FILE`, then the platform
  sound-theme candidates (macOS `Glass/Ping/Tink.aiff`, Linux freedesktop
  `.oga`; Windows has no theme candidate), and finally writes/plays the bundled
  PCM WAV (`notification_wav_bytes`) to the OS temp directory. The bundled WAV
  fallback is cross-platform and unit-tested; temp-file creation is atomic and
  tolerates a concurrent process winning the write race on Windows.
- Volume `0` is delivered as silence without spawning a player on every
  platform; volumes clamp to `100`.
- Windows requires PowerShell (`powershell` or `pwsh`). Toast creation needs
  an interactive desktop session and a Start-menu/AppUserModelID identity for
  `Goble`; the Inno installer creates the Start-menu shortcut, and the legacy
  `goble://conversation/<id>` launch URI is carried in the toast XML (the
  Windows click path activates the app; conversation-specific click routing is
  not wired, as noted above). The sound script uses WPF `MediaPlayer` and falls
  back to `System.Media.SoundPlayer` when PresentationCore/media is
  unavailable (the fallback has no per-play volume control).
- macOS notification delivery must run on the main thread and needs the user to
  allow notifications for the bundled app identity (`Goble`). `afplay` is
  present on macOS; missing `afplay` reports `Unsupported`.
- Linux requires a session D-Bus/notification daemon for banners and one of the
  sound players listed above for audio; missing tools/daemons report
  `Unsupported`/`Failed` with the real reason.
- Opening the OS notification settings launches `open
  x-apple.systempreferences:...` (macOS), `gnome-control-center notifications`
  / `systemsettings5 kcm_notifications` / `systemsettings kcm_notifications`
  (Linux, first available) or `explorer ms-settings:notifications` (Windows)
  directly, never through a shell; command construction is unit-tested for all
  three platforms on Linux.

### Windows (WinRT toast + WPF sound)

- Notification: PowerShell (`powershell` then `pwsh`) calls
  `Windows.UI.Notifications.ToastNotificationManager.CreateToastNotifier("Goble")`
  with a `ToastGeneric` XML toast carrying title/body, foreground activation,
  and 12-hex-char FNV group/tag values derived from the conversation and event
  for per-conversation grouping. Requires Windows 10 1809+ with a desktop
  session and an AppUserModelID/Start-menu shortcut for `Goble` (created by the
  Inno installer) for reliable toast display; Server Core/headless or a missing
  PowerShell returns `Unsupported`/`Failed` from the real process result.
  **Documented limitation:** clicking a Windows toast activates/focuses the app,
  but conversation-specific click routing is not wired through a registered URI
  protocol; the OS preferences button (`ms-settings:notifications`) is wired.
- Sound: PowerShell `-Sta` uses `System.Windows.Media.MediaPlayer` with
  `Volume = volume/100` playing the bundled WAV, with an in-script fallback to
  `System.Media.SoundPlayer` (which has no per-play volume control and plays at
  system volume) if WPF media is unavailable.

### Other platforms

Return `Unsupported("OS notifications are not supported on this platform")` /
`Unsupported("notification sounds are not supported on this platform")`; no
fake "sent" state is produced.

## Verification on a headless/remote host

There is no desktop session needed: tests inject either `RecordingBackend` or
the real `CommandBackend` pointed at a temporary `PATH` containing fake
`notify-send` and `paplay` scripts. Cross-platform command-construction tests
run on Linux for the macOS payload/afplay and Windows PowerShell toast/sound
scripts, escaping, grouping, volume, fallback and OS-settings launchers.

```
# Unit tests: decision/gating/throttle/persistence, Linux fake backend,
# bundled WAV fallback, macOS payload/afplay args, Windows toast/sound scripts
cargo test -p goble-app --lib notifications::tests

# macOS/Linux/Windows notification-settings command construction
cargo test -p goble-app --lib notification_settings_tests

# Integration test: real CommandBackend + fake notify-send/paplay sink
cargo test -p goble-app --test notifications_flow

# End-to-end preview report (writes /tmp/goble-work/out/notifications-e2e.txt)
cargo run -p goble-app --example notifications_preview

# Settings page previews (configured sounds ON / volume 42%)
GOBLE_PREVIEW_SCENES=notifications cargo run -p goble-app --example settings_preview
```

The e2e report is committed at
`docs/design/previews/notifications-e2e.txt`; it proves notifications ON/OFF,
sound ON/OFF independent of notifications, volume 42% passed to the player
(`--volume=27525`), volume 0 silent, action-needed (approval/question) and
finish triggers, focus suppression (visible conversation suppressed; background
and unfocused deliver), duplicate/throttle suppression, click-to-open
conversation, settings persistence/reload, and honest `Unsupported` on a
missing-tool path. The configured Settings → Notifications previews are
`docs/design/previews/settings-notifications-configured-{dark,light}.png` and
`docs/design/previews/settings-notifications-sound-configured-{dark,light}.png`.
