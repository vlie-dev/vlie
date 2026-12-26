#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""A language server that only asks `vlie/inputRequest`, over stdio.

The editor plugins' tests start it in place of `vlie lsp`. Once the client is
initialized it asks the questions of `QUESTIONS` in turn, and writes what the
client declared and answered to the file its argument names.
"""

import json
import sys

PROTOCOL = 5
QUESTIONS = [
    {"title": "Change header", "key": "name", "label": "New name", "kind": "text",
     "default": "Old"},
    {"title": "Change header", "key": "name", "label": "New name", "kind": "text",
     "default": "Dismissed"},
]


def read():
    length = None
    while line := sys.stdin.buffer.readline():
        if line == b"\r\n":
            return json.loads(sys.stdin.buffer.read(length))
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length":
            length = int(value)
    return None


def send(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
    sys.stdout.buffer.flush()


def main(report):
    seen = {"declared": None, "answers": []}

    def ask():
        number = len(seen["answers"])
        send({"id": f"input-{number}", "method": "vlie/inputRequest",
              "params": QUESTIONS[number]})

    def save():
        with open(report, "w", encoding="utf-8") as out:
            json.dump(seen, out)

    while message := read():
        method = message.get("method")
        if method == "initialize":
            experimental = message["params"]["capabilities"].get("experimental") or {}
            seen["declared"] = experimental.get("vlieInputRequest")
            send({"id": message["id"], "result": {
                "capabilities": {"experimental": {"vlie": {
                    "protocol": PROTOCOL, "serverRequests": ["vlie/inputRequest"]}}},
                "serverInfo": {"name": "vlie", "version": "0.0.0"}}})
        elif method == "initialized":
            ask()
        elif method == "exit":
            break
        elif method is None and str(message.get("id")).startswith("input-"):
            # An error reply has no `result`, unlike a dismissal's `null`.
            seen["answers"].append(message["result"] if "result" in message else message)
            save()
            if len(seen["answers"]) < len(QUESTIONS):
                ask()
        elif "id" in message and method is not None:
            send({"id": message["id"], "result": None})


if __name__ == "__main__":
    main(sys.argv[1])
