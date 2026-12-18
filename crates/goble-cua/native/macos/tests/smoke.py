"""Smoke the packaged Goble Swift native helper without requesting permissions or inspecting apps.

Run in a logged-in macOS desktop session:
  python3 crates/goble-cua/native/macos/tests/smoke.py \
      crates/goble-cua/native/macos/bin/darwin-arm64/<bundle>/goble-cua-helper.app/Contents/MacOS/goble-cua-native
"""
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time


def report_output(stdout, stderr):
    for label, output in [("stdout", stdout), ("stderr", stderr)]:
        if output:
            text = output.decode("utf-8", errors="replace") if isinstance(output, bytes) else output
            print(f"Goble CUA smoke command {label}:\n{text}", file=sys.stderr, flush=True)


def run_checked(command, timeout):
    try:
        return subprocess.run(command, check=True, capture_output=True, timeout=timeout)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        report_output(error.stdout, error.stderr)
        raise


def parse_startup_reply(result):
    try:
        return json.loads(result.stdout.decode("utf-8"))
    except (json.JSONDecodeError, UnicodeDecodeError):
        report_output(result.stdout, result.stderr)
        raise


def wait_for_exit(pid, seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        time.sleep(0.025)
    return False


def read_frame(stream):
    line = stream.readline()
    if not line:
        raise RuntimeError("helper closed before replying")
    return json.loads(line.decode("utf-8"))


def main():
    if __debug__ is False:
        raise RuntimeError("Run this assertion-based smoke without Python -O")
    executable = Path(sys.argv[1]).resolve(strict=True)
    key = hashlib.sha256(executable.read_bytes()).hexdigest()
    pid = None
    with tempfile.TemporaryDirectory(prefix="goble-cua-smoke-", dir="/tmp") as directory:
        os.chmod(directory, 0o700)
        try:
            started = run_checked([
                str(executable), "--ensure-shared",
                "--runtime-key", key,
                "--runtime-directory", directory,
                "--startup-timeout-ms", "20000",
            ], 30)
            ready = parse_startup_reply(started)
            assert ready.get("type") == "ready" and ready.get("runtimeKey") == key, ready
            pid = int(ready["pid"])
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                connection.settimeout(20)
                connection.connect(f"{directory}/{key}.sock")
                stream = connection.makefile("rwb", buffering=0)
                hello = {"type": "hello", "protocol": 1, "runtimeKey": key, "config": {
                    "maxRequestBytes": 1048576,
                    "maxResponseBytes": 33554432,
                    "axTimeoutMs": 3000,
                    "textEventIntervalMs": 0.25,
                    "maxClickHoldMs": 5000,
                    "screenshotTimeoutMs": 5000,
                    "timeoutMs": 30000,
                    "graceMs": 5000,
                }}
                stream.write((json.dumps(hello) + "\n").encode())
                admitted = read_frame(stream)
                assert admitted.get("type") == "ready" and admitted.get("pid") == pid, admitted

                def call(identifier, method, params):
                    frame = {"id": identifier, "method": method, "params": params}
                    stream.write((json.dumps(frame) + "\n").encode())
                    reply = read_frame(stream)
                    assert reply.get("id") == identifier, reply
                    if "error" in reply:
                        raise AssertionError(f"{method} failed: {reply['error']}")
                    return reply["result"]

                capabilities = call("caps", "getCapabilities", {})
                permissions = capabilities["permissions"]
                assert isinstance(permissions["accessibility"], bool), capabilities
                assert isinstance(permissions["screenRecording"], bool), capabilities
                assert capabilities.get("sessionLocked") in (True, False, None), capabilities

                status = call("status", "permissionStatus", {})
                assert status.get("platform") == "darwin", status
                assert isinstance(status.get("accessibility"), bool), status
                assert isinstance(status.get("screenRecording"), bool), status
                assert status.get("helper", {}).get("pid") == pid, status
                launch = status.get("launchApplication")
                assert isinstance(launch, dict) and launch.get("path", "").endswith(".app"), status
                assert launch.get("bundleId") in (
                    "com.goble.computer-use",
                    "com.goble.computer-use.dev",
                ), launch

                released = call("release-keys", "releaseHeldKeys", {"runId": "smoke-cleanup"})
                assert released.get("dispatched") is True, released

                connection.shutdown(socket.SHUT_WR)
                assert stream.read() == b"", "helper did not acknowledge connection cleanup"
                stream.close()
            assert wait_for_exit(pid, 10), "helper remained alive after its final connection closed"
            pid = None
            print("PASS: packaged Goble macOS helper capabilities, permission status, identity and cleanup")
        finally:
            if pid is not None:
                for action in (signal.SIGTERM, signal.SIGKILL):
                    try:
                        os.kill(pid, action)
                    except ProcessLookupError:
                        break
                    if wait_for_exit(pid, 5):
                        break


if __name__ == "__main__":
    main()
