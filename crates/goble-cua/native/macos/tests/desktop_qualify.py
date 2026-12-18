#!/usr/bin/env python3
"""Targeted macOS desktop qualification for the Goble CUA helper (TODO 2152).

Run on a real, logged-in macOS 14+ session after granting Accessibility and
Screen Recording to the built `goble-cua-helper.app`. It builds a tiny AppKit
fixture that owns its own window, drives it through the Rust
`goble-cua-helper` JSONL protocol, and prints PASS/FAIL plus an optional JSON
evidence report. It never touches other applications and never publishes or
signs release artifacts.

Exit codes:
  0  qualification passed
  2  blocked: missing Accessibility/Screen Recording permission or locked
     session (the helper's permissionStatus reported the concrete reason)
  1  assertion/protocol failure
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def main():
    if __debug__ is False:
        raise RuntimeError("Run without python -O; this script relies on assertions")
    parser = argparse.ArgumentParser()
    parser.add_argument("--helper", required=True, help="Rust goble-cua-helper executable")
    parser.add_argument("--fixture", help="Prebuilt DesktopFixture executable")
    parser.add_argument("--evidence", help="Write the JSON evidence report here")
    parser.add_argument("--allow-missing-permissions", action="store_true",
                        help="Exit 2 instead of failing when TCC permissions are missing")
    parser.add_argument("--system-input", action="store_true",
                        help="Also exercise explicit level-1 system pointer input (moves the real cursor)")
    args = parser.parse_args()

    helper = Path(args.helper).resolve(strict=True)
    fixture_source = Path(__file__).with_name("DesktopFixture.swift")
    tmp = tempfile.TemporaryDirectory(prefix="goble-cua-macos-qualify-")
    tmp_path = Path(tmp.name)
    report = {"platform": "macos", "steps": [], "helper": str(helper), "timestamp": int(time.time())}

    def step(name, ok, detail=None):
        report["steps"].append({"name": name, "ok": bool(ok), "detail": detail})
        mark = "PASS" if ok else "FAIL"
        print(f"{mark}: {name}" + (f" ({detail})" if detail else ""), flush=True)
        if not ok:
            raise AssertionError(f"{name}: {detail}")

    def save_report():
        if args.evidence:
            Path(args.evidence).parent.mkdir(parents=True, exist_ok=True)
            Path(args.evidence).write_text(json.dumps(report, indent=2) + "\n")
            print(f"evidence: {args.evidence}", flush=True)

    fixture_process = None
    helper_process = None
    try:
        if not args.fixture:
            if subprocess.run(["which", "xcrun"], stdout=subprocess.DEVNULL).returncode != 0:
                raise AssertionError("xcrun is required to build the Swift fixture")
            fixture = tmp_path / "GobleCuaDesktopFixture"
            subprocess.run(
                ["xcrun", "swiftc", "-O", "-framework", "AppKit", "-framework", "CoreGraphics",
                 str(fixture_source), "-o", str(fixture)],
                check=True,
            )
        else:
            fixture = Path(args.fixture).resolve(strict=True)

        fixture_process = subprocess.Popen(
            [str(fixture)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        initial_line = fixture_process.stdout.readline()
        if not initial_line:
            raise AssertionError(f"fixture exited early: {fixture_process.stderr.read()}")
        initial = json.loads(initial_line)
        fixture_pid = int(initial["pid"])
        report["fixture"] = initial

        helper_process = subprocess.Popen(
            [str(helper)] + (["--allow-system-input"] if args.system_input else []),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        sequence = 0

        def request(method, params=None):
            nonlocal sequence
            sequence += 1
            identifier = f"qualify-{sequence}"
            frame = {"id": identifier, "method": method, "params": params or {}}
            helper_process.stdin.write(json.dumps(frame) + "\n")
            helper_process.stdin.flush()
            line = helper_process.stdout.readline()
            if not line:
                raise AssertionError(f"helper closed before replying to {method}: {helper_process.stderr.read()}")
            reply = json.loads(line)
            if reply.get("id") != identifier:
                raise AssertionError(f"frame id mismatch: {reply}")
            if "error" in reply:
                raise RuntimeError(f"{method} failed: {reply['error']}")
            return reply["result"]

        def fixture_command(command):
            fixture_process.stdin.write(command + "\n")
            fixture_process.stdin.flush()
            return json.loads(fixture_process.stdout.readline())

        capabilities = request("getCapabilities")
        step("capabilities", capabilities.get("platform") == "macos"
             and capabilities.get("coordinateSpace") == "screenshot-pixels"
             and len(capabilities.get("disruptionLevels", [])) == 4,
             {"permissions": capabilities.get("permissions")})

        status = request("permissionStatus")
        accessibility = bool(status.get("accessibility"))
        screen_recording = bool(status.get("screenRecording"))
        locked = status.get("sessionLocked")
        if not accessibility or not screen_recording or locked is True:
            reason = (
                f"macOS permissions not ready: accessibility={accessibility}, "
                f"screenRecording={screen_recording}, sessionLocked={locked}; grant both in "
                "System Settings > Privacy & Security to the built goble-cua-helper.app, "
                "relaunch the helper, and rerun"
            )
            report["blocked_reason"] = reason
            save_report()
            print(f"BLOCKED: {reason}", flush=True)
            raise SystemExit(2)

        step("permissions", True, {"accessibility": accessibility, "screenRecording": screen_recording})

        app = request("getApp", {"selector": str(fixture_pid)})
        app_handle = app["appHandle"]
        step("getApp fixture", bool(app_handle) and app["authorization"]["persistable"] is True
             and len(app["authorization"]["id"]) == 64,
             {"authorization_id": app["authorization"]["id"]})

        windows = request("listWindows", {"appHandle": app_handle})
        matching = [w for w in windows if w.get("title") == "Goble CUA Desktop Fixture"]
        if not matching:
            raise AssertionError(f"fixture window missing from listWindows: {windows}")
        window_id = matching[0]["windowId"]
        step("listWindows", True, {"windowId": window_id, "bounds": matching[0]["bounds"]})

        state = request("getState", {
            "appHandle": app_handle,
            "windowId": window_id,
            "maxElements": 500,
            "maxDepth": 20,
            "details": True,
        })
        tree = state["tree"]
        snapshot_id = state["snapshotId"]

        def element_for(label):
            for line in tree.splitlines():
                if label in line and "[" in line:
                    start = line.find("[") + 1
                    end = line.find("]", start)
                    if end > start and line[start:end].isdigit():
                        return line[start:end]
            raise AssertionError(f"element {label!r} missing from tree:\n{tree}")

        button_id = element_for("Record click")
        editor_id = element_for("CUA test text")
        step("getState AX tree", True, {"snapshotId": snapshot_id, "buttonId": button_id, "editorId": editor_id})

        # Level 4: AX invoke must reach the button without moving the cursor.
        before = fixture_command("inspect")
        request("invoke", {
            "appHandle": app_handle,
            "windowId": window_id,
            "snapshotId": snapshot_id,
            "elementId": button_id,
        })
        after = fixture_command("inspect")
        step("level 4 AX invoke clicks fixture", after["clicks"] == before["clicks"] + 1,
             {"clicks_before": before["clicks"], "clicks_after": after["clicks"]})
        step("level 4 AX invoke does not move cursor", after["cursor"] == before["cursor"],
             {"cursor": after["cursor"]})

        # Level 4: AX setValue writes the editable fixture field without focus.
        state = request("getState", {"appHandle": app_handle, "windowId": window_id,
                                     "maxElements": 500, "maxDepth": 20, "details": True})
        snapshot_id = state["snapshotId"]
        editor_id = element_for("CUA test text")
        request("setValue", {
            "appHandle": app_handle,
            "windowId": window_id,
            "snapshotId": snapshot_id,
            "elementId": editor_id,
            "value": "qualified from goble cua",
        })
        after_set = fixture_command("inspect")
        step("level 4 AX setValue", after_set["text"] == "qualified from goble cua",
             {"text": after_set["text"]})

        # Screenshot capture via ScreenCaptureKit with coordinate metadata.
        shot = request("screenshot", {"appHandle": app_handle, "windowId": window_id})
        step("screenshot", shot.get("mimeType") == "image/png"
             and bool(shot.get("data")) and int(shot.get("pixelWidth", 0)) > 0
             and int(shot.get("pixelHeight", 0)) > 0,
             {"pixelWidth": shot.get("pixelWidth"), "pixelHeight": shot.get("pixelHeight")})

        # Level 4: background click at a screenshot pixel does not move the cursor.
        before_click = fixture_command("inspect")
        box = matching[0]["bounds"]
        # Click the fixture button center in screenshot pixels (relative to window).
        state_details = state
        tree = state_details["tree"]
        button_line = next((line for line in tree.splitlines() if "Record click" in line and "bounds=" in line), None)
        if button_line:
            bounds_text = button_line.split("bounds=")[-1]
            bx, by, bw, bh = (float(v) for v in bounds_text.strip("[]").split(","))
            click_x = (bx + bw / 2.0 - float(box["x"]))
            click_y = (by + bh / 2.0 - float(box["y"]))
        else:
            click_x, click_y = float(box["width"]) / 2.0, float(box["height"]) / 2.0
        request("click", {
            "appHandle": app_handle,
            "windowId": window_id,
            "x": click_x,
            "y": click_y,
        })
        after_click = fixture_command("inspect")
        step("level 4 background click", after_click["clicks"] == before_click["clicks"] + 1,
             {"clicks_before": before_click["clicks"], "clicks_after": after_click["clicks"]})
        step("level 4 background click does not move cursor",
             after_click["cursor"] == before_click["cursor"],
             {"cursor": after_click["cursor"]})

        # System input is disabled unless the helper was launched with the flag.
        if not args.system_input:
            try:
                request("click", {"appHandle": app_handle, "windowId": window_id,
                                  "x": click_x, "y": click_y, "useSystemPointer": True})
                raise AssertionError("level 1 system pointer click succeeded without --allow-system-input")
            except RuntimeError as error:
                step("system input gate disabled by default", "SYSTEM_INPUT_DISABLED" in str(error),
                     {"error": str(error)})
        else:
            before_system = fixture_command("inspect")
            request("activate", {"appHandle": app_handle})
            request("click", {"appHandle": app_handle, "windowId": window_id,
                              "x": click_x, "y": click_y, "useSystemPointer": True})
            after_system = fixture_command("inspect")
            step("level 1 explicit system pointer click", after_system["clicks"] == before_system["clicks"] + 1,
                 {"clicks_before": before_system["clicks"], "clicks_after": after_system["clicks"]})

        held = request("getHeldInputs")
        step("held inputs clean", held.get("count") == 0, held)

        try:
            helper_process.stdin.close()
        except Exception:
            pass
        fixture_command("close")
        report["ok"] = True
        save_report()
        print("PASS: macOS desktop qualification completed against the signed helper", flush=True)
    except SystemExit:
        raise
    except Exception as error:
        report["ok"] = False
        report["error"] = str(error)
        save_report()
        print(f"FAIL: {error}", file=sys.stderr, flush=True)
        raise SystemExit(1)
    finally:
        for process in (helper_process, fixture_process):
            if process is not None and process.poll() is None:
                process.kill()
                process.wait(timeout=5)
        tmp.cleanup()


if __name__ == "__main__":
    main()
