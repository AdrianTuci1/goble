# Goble — project rules

## Remote work and progress reporting
- The remote orchestrator on `worker2` is the implementation/test environment. Its status lives in `/srv/work/goble/.refs/STATUS.md`; its checklist is `/srv/work/goble/.refs/TODO.md`.
- Keep a **10-minute monitor** running for remote work (local background job). On every new commit or checked-item delta, report to the owner: commit hash + subject, what finished, remaining unchecked count. On `phase: finished` with 0 unchecked, report DONE and deliver the requested remote preview photos.
- The remote host has **no GitHub push credentials**: fetch its commits directly over SSH (`git fetch worker2:/srv/work/goble feat/desktop-redesign`), merge/rebase locally, then push to origin. Never assume origin has the remote's latest commits.
- If the remote run stalls, check disk first (`df -h /`, `cargo target` growth); ENOSPC stalls the orchestrator silently. Free `/srv/work/goble/target` when needed and restart the service.

## Evidence and builds
- For UI work, the owner wants **photos from remote previews** (`docs/design/previews/`), not local screenshots. Do not build/launch locally unless the owner explicitly asks.
- Keep PR #35 (`feat/desktop-redesign` → `main`) updated; never title or describe it with "DSH".

## Repository hygiene
- Never commit `functii.py`, `goble_store.sqlite.bak-*`, `.refs/`, or local build output.
- `.refs/` is git-excluded; reference assets live in `docs/design/` when intended for the repo.
