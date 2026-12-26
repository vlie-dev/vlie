# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Exercise a release binary's CLI analysis and LSP stdio transport."""

import argparse
import json
import os
from pathlib import Path
from queue import Empty, Queue
import shutil
import subprocess
import sys
import tempfile
from threading import Thread
from time import monotonic, sleep

FIXTURE = Path(__file__).resolve().parent / "test-fixtures" / "release-smoke"
DOCUMENTS = {
    "JavaSmoke.java": ("java", "J08001"),
    "KotlinSmoke.kt": ("kotlin", "K08001"),
}
TIMEOUT = 60
MAX_DIAGNOSTIC_ATTEMPTS = 5
SERVER_CANCELLED = -32802


def check_project(binary, project):
    result = subprocess.run(
        [binary, "check", "--no-sync", "--format", "json", "--limit", "0", str(project)],
        cwd=project, capture_output=True, timeout=TIMEOUT,
    )
    if result.returncode != 1:
        raise ValueError(f"check exited {result.returncode}, expected 1\n"
                         f"{result.stderr.decode('utf-8', errors='replace')}")
    diagnostics = [json.loads(line) for line in result.stdout.splitlines()]
    errors = sorted((item["file"], item["code"]) for item in diagnostics
                    if "skipped_extensions" not in item and item["severity"] == "error")
    expected = [(name, code) for name, (_, code) in DOCUMENTS.items()]
    if errors != expected:
        raise ValueError(f"check returned {errors!r}, expected {expected!r}")


def read_messages(stream, messages):
    try:
        while True:
            headers = {}
            while (line := stream.readline()) != b"\r\n":
                if not line:
                    raise EOFError("server closed stdout")
                name, value = line.decode("ascii").split(":", 1)
                headers[name.lower()] = value.strip()
            length = int(headers["content-length"])
            if length <= 0:
                raise ValueError(f"invalid LSP Content-Length {length}")
            body = stream.read(length)
            if len(body) != length:
                raise EOFError("server closed stdout mid-message")
            messages.put(json.loads(body))
    except (OSError, EOFError, ValueError, KeyError) as error:
        messages.put(error)


class LspProbe:
    def __init__(self, process):
        self.process = process
        self.messages = Queue()
        self.deadline = monotonic() + TIMEOUT
        self.request_id = 0
        self.reader = Thread(
            target=read_messages, args=(process.stdout, self.messages), daemon=True,
        )
        self.reader.start()

    def remaining(self):
        return max(0, self.deadline - monotonic())

    def send(self, method, params=None, request_id=None):
        message = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            message["params"] = params
        if request_id is not None:
            message["id"] = request_id
        body = json.dumps(message, ensure_ascii=False).encode("utf-8")
        self.process.stdin.write(f"Content-Length: {len(body)}\r\n\r\n".encode("ascii") + body)
        self.process.stdin.flush()

    def receive(self, context):
        try:
            remaining = self.remaining()
            if not remaining:
                raise Empty
            message = self.messages.get(timeout=remaining)
        except Empty as error:
            raise ValueError(f"{context}: timed out waiting for the server") from error
        if isinstance(message, Exception):
            raise ValueError(f"{context}: {message}") from message
        if message.get("jsonrpc") != "2.0":
            raise ValueError(f"{context}: invalid JSON-RPC message {message!r}")
        return message

    def request(self, method, params=None):
        for _ in range(MAX_DIAGNOSTIC_ATTEMPTS):
            if not self.remaining():
                raise ValueError(f"{method}: timed out waiting for the server")
            self.request_id += 1
            self.send(method, params, self.request_id)
            reply = self.receive(method)
            while "method" in reply and "id" not in reply:
                reply = self.receive(method)  # Skip server notifications.
            if "method" in reply or reply.get("id") != self.request_id:
                raise ValueError(f"{method}: unexpected response {reply!r}")
            if "result" in reply and "error" not in reply:
                return reply["result"]
            error = reply.get("error")
            if (method != "textDocument/diagnostic" or "result" in reply
                    or not isinstance(error, dict) or error.get("code") != SERVER_CANCELLED):
                raise ValueError(f"{method}: unexpected response {reply!r}")
        raise ValueError(f"{method}: server cancelled all {MAX_DIAGNOSTIC_ATTEMPTS} attempts")

    def wait_for_indexing(self):
        while True:
            notice = self.receive("workspace indexing")
            if ("method" not in notice or "id" in notice):
                raise ValueError(f"workspace indexing: unexpected message {notice!r}")
            if (notice["method"] == "$/logTrace"
                    and notice.get("params", {}).get("message", "").startswith("indexed")):
                return


def check_lsp(binary, project):
    with tempfile.TemporaryFile() as stderr, subprocess.Popen(
        [binary, "lsp"], cwd=project, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=stderr,
    ) as process:
        probe = LspProbe(process)
        try:
            root = project.as_uri()
            result = probe.request("initialize", {
                "processId": None,
                "trace": "messages",
                "initializationOptions": {"trusted": False},
                "rootUri": root,
                "workspaceFolders": [{"uri": root, "name": project.name}],
                "capabilities": {"textDocument": {"diagnostic": {}}},
            })
            if not isinstance(result.get("capabilities", {}).get("diagnosticProvider"), dict):
                raise ValueError(f"initialize: missing diagnostic provider in {result!r}")
            probe.send("initialized", {})
            probe.wait_for_indexing()
            for name, (language, code) in DOCUMENTS.items():
                source = project / name
                uri = source.as_uri()
                probe.send("textDocument/didOpen", {"textDocument": {
                    "uri": uri, "languageId": language, "version": 1,
                    "text": source.read_text(encoding="utf-8"),
                }})
                report = probe.request("textDocument/diagnostic", {"textDocument": {"uri": uri}})
                errors = [item.get("code") for item in report.get("items", [])
                          if item.get("severity") == 1]
                if report.get("kind") != "full" or errors != [code]:
                    raise ValueError(f"diagnostic pull for {name}: expected {code}, got {report!r}")
            if probe.request("shutdown") is not None:
                raise ValueError("shutdown: expected a null result")
            probe.send("exit")
            # Leave stdin open until the child exits, so EOF cannot stand in for exit.
            status = process.wait(timeout=probe.remaining())
            if status != 0:
                raise ValueError(f"lsp exited {status}, expected 0")
        except Exception:
            process.kill()
            process.wait()
            stderr.seek(0)
            sys.stderr.write(stderr.read().decode("utf-8", errors="replace"))
            raise
        finally:
            probe.reader.join()


def check_daemon(directory):
    """Expect that the daemon ran the check and the session, and has left."""
    deadline = monotonic() + TIMEOUT
    while True:
        logs = [path.read_text(encoding="utf-8") for path in directory.glob("vlie/*.log")]
        log = "".join(logs)
        calls = {name: log.count(f" runs a {name} call") for name in ("command", "lsp")}
        if calls != {"command": 1, "lsp": 1}:
            raise ValueError(f"the daemon ran {calls!r}, expected one of each\n{log}")
        if log.count(" started ") == log.count(" stopped, "):
            return
        if monotonic() >= deadline:
            raise ValueError(f"the daemon still runs\n{log}")
        sleep(0.1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    for name in ("VLIE_NO_DAEMON", "VLIE_DAEMON_ADDRESS", "VLIE_DAEMON_ADDR"):
        os.environ.pop(name, None)
    # The daemon leaves with its last client, so none outlives the smoke test,
    # and logs each call it runs.
    os.environ["VLIE_DAEMON_IDLE_SECS"] = "0"
    os.environ["VLIE_LOG"] = "warn,vlied::daemon=debug"
    # A socket's path has little room, and macOS's own temporary directory
    # leaves too little.
    short = None if os.name == "nt" else "/tmp"
    try:
        with (tempfile.TemporaryDirectory(prefix="vlie release smoke ") as directory,
              tempfile.TemporaryDirectory(prefix="vlie", dir=short,
                                          ignore_cleanup_errors=True) as daemon):
            os.environ["VLIE_DAEMON_DIR"] = daemon
            project = Path(directory).resolve() / "project"
            shutil.copytree(FIXTURE, project)
            check_project(binary, project)
            print("Release smoke: Java and Kotlin CLI diagnostics passed", flush=True)
            check_lsp(binary, project)
            print("Release smoke: LSP initialize, diagnostics, and shutdown passed", flush=True)
            check_daemon(Path(daemon))
            print("Release smoke: the daemon ran both and left")
    except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"Release smoke: {error}\n")


if __name__ == "__main__":
    main()
