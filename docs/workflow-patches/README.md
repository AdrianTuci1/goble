# Workflow patches (workflow-scope fallback)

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

or paste the changed files through the GitHub web editor with a
workflow-capable account. The rest of the change (scripts, packaging, source,
tests, docs) does not touch `.github/workflows/` and applies independently.

The packaging contract test (`crates/goble-cua/tests/packaging_contract.rs`)
accepts either the applied workflow or this exact patch and verifies with
`git apply --check` that the patch still applies cleanly to the current
workflow. Until the patches are applied, GitHub-triggered release builds keep
the old build set (no webview feature, no CUA helpers, old Windows packaging)
and the new Linux/Windows desktop CI jobs do not run; `scripts/release.sh` and
the packaging scripts already implement the new set locally.
