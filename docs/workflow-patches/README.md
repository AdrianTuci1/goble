# Workflow patches (history / fallback)

> **Status:** these patches are already applied on this branch in commit
> `f5b2cfcc` (`.github/workflows/ci.yml` and `.github/workflows/release.yml`).
> They are kept as a reference and as a fallback for applying the same workflow
> changes to a branch whose workflow files are still at the pre-parity base.

The packaging/notification/platform-support change edits two GitHub Actions
workflows:

- `.github/workflows/release.yml` — builds `goble-app` with the `webview`
  feature and the Linux GTK/WebKitGTK build deps, excludes the Unix PTY daemon
  on Windows (in-process ConPTY there), builds `goble-cua-helper` on every
  desktop target, builds the Windows `.NET`/UIA helper with .NET 10, builds
  and signs the macOS Swift helper app, and passes all helpers to the packaging
  scripts.
- `.github/workflows/ci.yml` — adds the Linux/Windows desktop-platform unit
  jobs and path triggers for notifications, updater, CUA and packaging tests.

GitHub rejects pushes from OAuth tokens without `workflow` scope when a commit
touches `.github/workflows/**`. If the branch push is rejected for that reason
and the workflow changes cannot be pushed directly, the exact diffs are kept
here ([ci.yml.patch](ci.yml.patch) and [release.yml.patch](release.yml.patch)).

To apply them on a branch whose workflow files are at the base revision:

```sh
git apply docs/workflow-patches/ci.yml.patch
git apply docs/workflow-patches/release.yml.patch
```

or paste the changed files through the GitHub web editor. The rest of the
change (scripts, packaging, source, tests, docs) does not touch
`.github/workflows/` and applies independently. The patches apply only to the
pre-parity workflow files; on this branch they are already applied.

The packaging contract test (`crates/goble-cua/tests/packaging_contract.rs`)
accepts either the applied workflow or the exact patch when the workflow is at
the base revision, and verifies with `git apply --check` that the fallback
patch still applies in the latter case.
