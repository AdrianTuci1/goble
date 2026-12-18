"""Smoke the Rust goble-cua-helper JSONL process bridged to the signed Swift helper.

Requires GOBLE_CUA_MACOS_HELPER to point at the built helper executable inside
`goble-cua-helper.app` (or the .app bundle). Runs in a logged-in macOS desktop
session and does not request Accessibility/Screen Recording permissions.
"""
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import time


def main():
    helper = Path(sys.argv[1]).resolve(strict=True)
    native = os.environ.get("GOBLE_CUA_MACOS_HELPER", "")
    if not native:
        raise SystemExit("GOBLE_CUA_MACOS_HELPER must point at the built native helper")
    process = subprocess.Popen(
        [str(helper)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        bufsize=0,
    )
    deadline = time.monotonic() + 60
    next_id = 0

    def read_line():
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise AssertionError("bridge helper exceeded its deadline")
        ready, _, _ = select.select([process.stdout], [], [], remaining)
        if not ready:
            raise AssertionError("bridge helper did not reply before deadline")
        line = process.stdout.readline()
        if not line:
            raise AssertionError("bridge helper closed before replying")
        return json.loads(line.decode("utf-8"))

    def request(method, params=None):
        nonlocal next_id
        next_id += 1
        identifier = f"smoke-{next_id}"
        frame = {"id": identifier, "method": method, "params": params or {}}
        process.stdin.write((json.dumps(frame) + "\n").encode())
        process.stdin.flush()
        reply = read_line()
        assert reply.get("id") == identifier, reply
        return reply

    try:
        caps_reply = request("getCapabilities")
        assert "result" in caps_reply, caps_reply
        caps = caps_reply["result"]
        assert caps.get("platform") == "macos", caps
        assert caps.get("coordinateSpace") == "screenshot-pixels", caps
        assert caps.get("browser") is False, caps
        assert len(caps.get("disruptionLevels", [])) == 4, caps
        assert "getState" in caps.get("methods", []), caps
        assert "unavailable" not in str(caps.get("platformStatus", "")), caps

        status_reply = request("permissionStatus")
        assert "result" in status_reply, status_reply
        status = status_reply["result"]
        assert status.get("platform") == "macos", status
        assert status.get("helperAvailable") is True, status
        assert isinstance(status.get("accessibility"), bool), status
        assert isinstance(status.get("screenRecording"), bool), status

        held = request("getHeldInputs")["result"]
        assert held.get("count") == 0, held
        released = request("releaseHeldInputs")["result"]
        assert released.get("released") is True, released

        unknown = request("bogusMethod")
        assert unknown.get("error", {}).get("code") == "UNKNOWN_METHOD", unknown

        process.stdin.close()
        process.stdin = None
        stdout, stderr = process.communicate(timeout=15)
        if process.returncode != 0:
            raise AssertionError(
                f"bridge helper exited {process.returncode}: {stderr.decode('utf-8', 'replace')}"
            )
        if stdout.strip():
            raise AssertionError(f"unexpected extra bridge output: {stdout!r}")
        print("PASS: Rust goble-cua-helper bridged to the signed Swift macOS helper")
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)
        for stream in (process.stdin, process.stdout, process.stderr):
            if stream is not None and not stream.closed:
                stream.close()


if __name__ == "__main__":
    main()
