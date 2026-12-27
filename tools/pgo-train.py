#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""The workload that trains the release build's PGO and BOLT profiles.

    tools/pgo-train.py list [--bolt] [--half] [--language LANG]
    tools/pgo-train.py run <vlied> [--bolt] [--half] [--project NAME] [--parallel]
        [--profiles DIR | --static-profile FILE --merge-fdata TOOL]

`run` uses each training project the way people do: from the command line,
through an editor session, and through an agent's Starlark scripts. Every
scenario runs twice, first with an empty cache (a cold start) and then with
the cache the first pass left (a warm one). Nothing writes to a project's
sources; a `.vlie.toml` with a longer script deadline is there for the run.
A crash, a scenario that gets no answer, or a missing project fails the run,
because a profile of less work would optimize for something else.

With `--profiles`, each scenario's raw profiles go to a directory of its own,
so `tools/pgo.sh merge` can weigh them: a whole-project check runs far more
code than an editor session and would drown it. A run adds its counters to the
scenario's file, because a profile takes 40 MB and there are thousands of runs.

The threads of an instrumented engine share its counters and slow each other
down: with four of them a check of vavr takes twice the processor time and is
no faster. With `--parallel` each engine gets one thread, and as many projects
as the machine has cores train at once.

`--bolt` is the workload of BOLT's instrumented binary, which writes a profile
of its own for each process: three projects of each kind, and one process for
each scenario and start. `--static-profile` names the one path at which the
instrumented copy of a static binary writes; see `Trainer.collect`.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from queue import Empty, Queue
from threading import Thread
from time import monotonic, sleep

ROOT = Path(__file__).resolve().parent.parent

# Ten projects of each kind with different loads. BOLT's instrumented runs
# repeat the workload on the Linux builds, so they take three of each.
PROJECTS = {
    "java": {
        "hikaricp": "small, few dependencies",
        "jsoup": "small parser",
        "dropwizard-metrics": "many small modules",
        "commons-lang": "utility library with large files",
        "vavr": "deep generics and inference",
        "palatable-lambda": "higher-kinded generics and lambdas",
        "guice": "reflection and annotations",
        "jackson-databind": "typical project with a classpath",
        "roaringbitmap": "arithmetic and long method bodies",
        "checkstyle": "many files",
    },
    "kotlin": {
        "springmockk": "small, Spring classpath",
        "hoplite": "small modules, data classes",
        "ktfmt": "compiler classpath",
        "ktlint": "many rules over the compiler's tree",
        "valiktor": "DSL and extension functions",
        "noir": "terminal UI",
        "lets-plot-kotlin": "large API with default arguments",
        "jetbrains-markdown": "multiplatform parser",
        "kotlin-result": "multiplatform, inline functions",
        "turbine": "multiplatform coroutines",
    },
    "mixed": {
        "jackson-module-kotlin": "small, Kotlin over Java",
        "retrofit": "Java library with Kotlin callers",
        "resilience4j": "many modules",
        "mapstruct": "annotation processor",
        "moshi": "generics and code generation",
        "javalin": "Kotlin library for Java callers",
        "spring-data-redis": "Spring classpath, long interfaces",
        "jooby": "many modules, web framework",
        "pmd": "large, one file of 78,000 lines",
        "kotlinpoet": "code generator with long expressions",
    },
}
BOLT = ("jsoup", "vavr", "jackson-databind", "hoplite", "ktlint", "kotlin-result",
        "jackson-module-kotlin", "moshi", "mapstruct")

TIMEOUT = 1800

# An instrumented engine is several times slower, so a script that takes ten
# seconds for a user can pass the default deadline of a minute here.
CONFIG = "[starlark]\nscript_deadline_seconds = 600\n"
# Requests that may meet a file still being analyzed answer with these codes
# and expect the client to ask again (LSP 3.18, ContentModified and
# ServerCancelled).
RETRY = (-32801, -32802)
MCP_META = {
    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
    "io.modelcontextprotocol/clientCapabilities": {},
}


class Failure(Exception):
    pass


class UnusableProfile(Exception):
    pass


def selected(language=None, bolt=False, project=None, half=False):
    names = [name for kind, projects in PROJECTS.items() if language in (None, kind)
             for name in list(projects)[::2 if half else 1]]
    if bolt:
        names = [name for name in names if name in BOLT]
    if project:
        if project not in names:
            raise Failure(f"{project} isn't a training project")
        names = [project]
    return names


class Source:
    """A source file a scenario works on, chosen the same way on each run."""

    def __init__(self, root, name, text):
        self.path = root / name
        self.name = name
        self.text = text
        self.language = "kotlin" if name.endswith(".kt") else "java"
        self.lines = text.split("\n")

    def words(self, count):
        """Positions of up to `count` identifiers, spread through the file."""
        found = []
        comment = False
        for row, line in enumerate(self.lines):
            # A block comment need not start its lines with an asterisk.
            inside = comment
            comment = "*/" not in line if comment else line.lstrip().startswith("/*") and "*/" not in line
            if inside or line.lstrip().startswith(("*", "/", "import ", "package ")):
                continue
            match = re.search(r"\b[a-zA-Z_]\w{3,}\b(?=\s*[(.])", line)
            if match and match.group() not in ("return", "while", "switch", "catch", "super"):
                # LSP counts UTF-16 units.
                column = len(line[:match.start()].encode("utf-16-le")) // 2
                found.append(({"line": row, "character": column + 1}, match.group()))
        step = max(1, len(found) // count)
        return found[::step][:count]


def sources(root):
    """For each language, the production file nearest 400 lines and the next
    one, which a tracked file list and a tie on the name make repeatable."""
    listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z", "*.java", "*.kt"],
                            capture_output=True, check=True, timeout=TIMEOUT)
    names = sorted(n for n in listed.stdout.decode("utf-8").split("\0") if n)
    main = [n for n in names if not re.search(r"test|sample|example|benchmark", n, re.IGNORECASE)]
    chosen = []
    for suffix in (".java", ".kt"):
        ranked = []
        for name in (n for n in main if n.endswith(suffix)):
            try:
                text = (root / name).read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError):
                continue
            ranked.append((abs(text.count("\n") - 400), name, text))
        ranked.sort(key=lambda item: item[:2])
        chosen += [Source(root, name, text) for _, name, text in ranked[:2]]
    if not chosen:
        raise Failure(f"{root.name} has no source file to work on")
    return chosen


class Server:
    """A JSON-RPC server on a child process's standard streams."""

    def __init__(self, command, env, framed):
        self.framed = framed
        self.log = tempfile.TemporaryFile()
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=self.log, env=env)
        self.messages = Queue()
        self.last_id = 0
        Thread(target=self._read, daemon=True).start()

    def _read(self):
        stream = self.process.stdout
        try:
            while line := stream.readline():
                if self.framed:
                    length = 0
                    while line.strip():
                        name, value = line.decode("ascii").split(":", 1)
                        if name.lower() == "content-length":
                            length = int(value)
                        line = stream.readline()
                    line = stream.read(length)
                self.messages.put(json.loads(line))
        except (OSError, ValueError) as error:
            self.messages.put(error)
        self.messages.put(None)

    def send(self, message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode("utf-8")
        head = f"Content-Length: {len(body)}\r\n\r\n".encode("ascii") if self.framed else b""
        self.process.stdin.write(head + body + (b"" if self.framed else b"\n"))
        self.process.stdin.flush()

    def notify(self, method, params):
        self.send({"method": method, "params": params})

    def receive(self, awaited):
        try:
            message = self.messages.get(timeout=TIMEOUT)
        except Empty:
            message = None
        if not isinstance(message, dict):
            self.process.kill()
            self.log.seek(0)
            log = self.log.read().decode("utf-8", errors="replace")[-4000:]
            raise Failure(f"no answer to {awaited}: {message}\n{log}")
        if "method" in message and "id" in message:
            items = message.get("params", {}).get("items", [])
            configuration = message["method"] == "workspace/configuration"
            self.send({"id": message["id"], "result": [None] * len(items) if configuration else None})
        return message

    def request(self, method, params):
        """The reply to one request, asked again while the server says so."""
        for _ in range(20):
            self.last_id += 1
            self.send({"id": self.last_id, "method": method, "params": params})
            while (reply := self.receive(method)).get("id") != self.last_id or "method" in reply:
                pass
            if reply.get("error", {}).get("code") not in RETRY:
                return reply
        raise Failure(f"{method}: the server kept cancelling the request")

    def wait_for(self, text):
        """Waits for the trace message that starts with `text`."""
        while True:
            message = self.receive(text)
            if (message.get("method") == "$/logTrace"
                    and message["params"].get("message", "").startswith(text)):
                return

    def finish(self):
        self.process.stdin.close()
        try:
            code = self.process.wait(timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            self.process.kill()
            raise Failure("the server didn't exit") from None
        self.log.seek(0)
        log = self.log.read().decode("utf-8", errors="replace")[-4000:]
        self.log.close()
        if code != 0:
            raise Failure(f"the server exited {code}\n{log}")


def callers():
    """This process and those that started it, which name the binary as well."""
    found = set()
    process = str(os.getpid())
    while process not in ("", "0", "1") and process not in found:
        found.add(process)
        process = subprocess.run(["ps", "-o", "ppid=", "-p", process], capture_output=True,
                                 text=True, check=False).stdout.strip()
    return found


class Trainer:
    def __init__(self, binary, corpus, args):
        self.binary = str(Path(binary).resolve())
        self.corpus = corpus
        self.profiles = args.profiles and args.profiles.resolve()
        self.bolt = args.bolt
        self.parallel = args.parallel
        self.static_profile = args.static_profile
        self.merge_fdata = args.merge_fdata
        self.collected = 0
        self.callers = callers() if self.static_profile else set()

    def env(self, scenario, cache):
        env = {**os.environ, "XDG_CACHE_HOME": str(cache), "LOCALAPPDATA": str(cache),
               "VLIE_NO_DAEMON": "1"}
        if self.parallel:
            env["VLIE_JOBS"] = "1"
        if self.profiles:
            directory = self.profiles / scenario
            directory.mkdir(parents=True, exist_ok=True)
            env["LLVM_PROFILE_FILE"] = str(directory / "vlie-%m.profraw")
        return env

    def collect(self):
        """Moves the profile a static binary left to a name of its own.

        The BOLT runtime forks a process from the instrumented binary, which
        writes the complete profile to one fixed path after the binary exits,
        then exits too. A profile taken earlier is cut off, and the next run
        would overwrite this one."""
        if not self.static_profile:
            return
        for _ in range(600):
            found = subprocess.run(["pgrep", "-f", self.binary], capture_output=True,
                                   text=True, check=False).stdout.split()
            if not set(found) - self.callers:
                break
            sleep(0.1)
        else:
            raise Failure("the BOLT profile writer still runs after 60 s")
        path = self.static_profile
        usable = path.is_file() and path.stat().st_size > 0 and subprocess.run(
            [self.merge_fdata, path], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            check=False).returncode == 0
        if not usable:
            path.unlink(missing_ok=True)
            raise UnusableProfile
        self.collected += 1
        path.rename(f"{path}.{self.collected}")

    def command(self, env, *args, statuses=(0, 1)):
        # No pipes: the profile writer of a static binary holds them open until
        # the binary is reaped, and a read to their end comes before that.
        with tempfile.TemporaryFile() as log:
            code = subprocess.run([self.binary, "--oneshot", *map(str, args)], env=env, check=False,
                                  stdout=subprocess.DEVNULL, stderr=log, timeout=TIMEOUT).returncode
            log.seek(0)
            errors = log.read()
        # 1 means the command found something, as a check of a corpus project
        # does; anything else is a crash or a failed start.
        # 2 is also a wrong argument, which would train nothing.
        if code not in statuses or b"usage: vlie" in errors:
            raise Failure(f"{args[0]} exited {code}\n" + errors.decode("utf-8", errors="replace")[-4000:])
        self.collect()

    def cli(self, root, files, cache):
        """A whole check, the check after an edit, and questions."""
        env = self.env("cli", cache)
        place = ("--project", root, "--no-sync")
        self.command(env, "check", "--all", *place)
        if self.bolt:
            return
        # Each command is a process that opens the project again, so one file
        # of each language and one name in it are enough.
        files = list({source.language: source for source in reversed(files)}.values())
        with tempfile.TemporaryDirectory() as scratch:
            for source in files:
                edited = Path(scratch) / f"edited{source.path.suffix}"
                edited.write_text(source.text + "\n// An edit.\n", encoding="utf-8")
                self.command(env, "check", source.path, *place,
                             "--overlay", f"{source.path}={edited}")
        place = ("--root", root, "--no-sync")
        for source in files:
            self.command(env, "fmt", "--check", "--no-cache", source.path)
            self.command(env, "outline", source.path, *place)
            for position, word in source.words(1):
                at = f"{source.path}:{position['line'] + 1}:{position['character'] + 1}"
                # 2 and 3 are targets it can't resolve or find, valid answers.
                for question in ("def", "refs", "hover"):
                    self.command(env, question, at, *place, statuses=(0, 1, 2, 3))
                self.command(env, "symbols", word, *place, statuses=(0, 1, 2, 3))

    def lsp(self, root, files, cache):
        """An editor session: open, read, type, look around, change."""
        server = Server([self.binary, "--oneshot", "lsp"], self.env("lsp", cache), framed=True)
        reply = server.request("initialize", {
            "processId": None, "trace": "messages", "rootUri": root.as_uri(),
            "workspaceFolders": [{"uri": root.as_uri(), "name": root.name}],
            "capabilities": {
                "workspace": {"configuration": True},
                "textDocument": {
                    "diagnostic": {},
                    "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {
                        "valueSet": ["quickfix", "source", "refactor"]}}},
                    "codeLens": {"resolveSupport": {"properties": ["command"]}},
                    "semanticTokens": {"requests": {"full": {"delta": True}, "range": True},
                                       "tokenTypes": [], "tokenModifiers": [],
                                       "formats": ["relative"]},
                },
            },
        })
        if "result" not in reply:
            raise Failure(f"initialize: {reply}")
        server.notify("initialized", {})
        server.wait_for("indexed")
        for source in files:
            document = {"uri": source.path.as_uri()}
            server.notify("textDocument/didOpen", {"textDocument": {
                **document, "languageId": source.language, "version": 1, "text": source.text}})
            if "result" not in (reply := server.request("textDocument/diagnostic",
                                                        {"textDocument": document})):
                raise Failure(f"diagnostics of {source.name}: {reply}")
            self.read(server, source, document)
            self.type(server, source, document)
        for source in files:
            server.notify("textDocument/didClose", {"textDocument": {"uri": source.path.as_uri()}})
        server.request("shutdown", None)
        server.notify("exit", None)
        server.finish()
        self.collect()

    @staticmethod
    def read(server, source, document):
        """What an editor asks of a file it shows, then what a reader asks."""
        whole = {"start": {"line": 0, "character": 0},
                 "end": {"line": len(source.lines), "character": 0}}
        for method in ("documentSymbol", "foldingRange", "semanticTokens/full", "codeLens"):
            server.request(f"textDocument/{method}", {"textDocument": document})
        server.request("textDocument/inlayHint", {"textDocument": document, "range": whole})
        server.request("textDocument/formatting", {
            "textDocument": document, "options": {"tabSize": 4, "insertSpaces": True}})
        for position, word in source.words(4):
            at = {"textDocument": document, "position": position}
            for method in ("hover", "definition", "typeDefinition", "implementation",
                           "documentHighlight", "signatureHelp", "prepareRename"):
                server.request(f"textDocument/{method}", at)
            server.request("textDocument/references",
                           {**at, "context": {"includeDeclaration": True}})
            server.request("textDocument/codeAction", {
                "textDocument": document, "range": {"start": position, "end": position},
                "context": {"diagnostics": []}})
            server.request("workspace/symbol", {"query": word})
            server.request("textDocument/rename", {**at, "newName": f"{word}Renamed"})

    @staticmethod
    def type(server, source, document):
        """Types a member access one key at a time, completes it, erases it."""
        version = 1
        for position, word in source.words(2):
            line = position["line"]
            typed = f"{word[:3]}."
            for key in range(len(typed)):
                version += 1
                at = {"line": line, "character": key}
                server.notify("textDocument/didChange", {
                    "textDocument": {**document, "version": version},
                    "contentChanges": [{"range": {"start": at, "end": at}, "text": typed[key]}]})
                server.request("textDocument/completion", {
                    "textDocument": document, "position": {"line": line, "character": key + 1}})
            server.request("textDocument/diagnostic", {"textDocument": document})
            version += 1
            server.notify("textDocument/didChange", {
                "textDocument": {**document, "version": version},
                "contentChanges": [{"range": {
                    "start": {"line": line, "character": 0},
                    "end": {"line": line, "character": len(typed)}}, "text": ""}]})
            server.request("textDocument/diagnostic", {"textDocument": document})

    def mcp(self, root, files, cache):
        """An agent's session: Starlark scripts that read, then dry runs."""
        server = Server([self.binary, "--oneshot", "mcp", "--root", str(root)],
                        self.env("mcp", cache), framed=False)

        def evaluate(name, needed=True, **values):
            script = (ROOT / "tools/pgo-scripts" / f"{name}.star").read_text(encoding="utf-8")
            # A script is self-contained text, so its inputs come first.
            inputs = "".join(f"{key} = {json.dumps(value)}\n" for key, value in values.items())
            arguments = {"script": inputs + script, "no_sync": True}
            if name in ("rename", "signature"):
                arguments |= {"mode": "dry_run", "allow_dirty": True}
            reply = server.request("tools/call", {"name": "vlie_eval", "arguments": arguments,
                                                  "_meta": MCP_META})
            answered = "result" in reply and not reply["result"].get("isError")
            if needed and not answered:
                raise Failure(f"{name}.star: {json.dumps(reply)[:2000]}")
            return answered

        evaluate("overview")
        # A question about relations reads the whole project and each dry run
        # checks it again, so one file of each language is enough.
        for source in {source.language: source for source in reversed(files)}.values():
            path = source.path.relative_to(root).as_posix()
            evaluate("relations", path=path)
            evaluate("diagnostics", path=path)
            # Some targets can't be renamed, as an override of a library
            # method, and that refusal is an answer too.
            evaluate("rename", needed=False, path=path, index=0)
            if source.language == "java":
                evaluate("signature", needed=False, path=path, index=0)
        server.finish()
        self.collect()

    def project(self, name):
        root = self.corpus / name
        if not root.is_dir():
            raise Failure(f"training project {name} is missing from {self.corpus}")
        root = root.resolve()
        files = sources(root)
        config = root / ".vlie.toml"
        written = not config.exists()
        if written:
            config.write_text(CONFIG, encoding="utf-8")
        try:
            for scenario in ("cli", "lsp", "mcp"):
                self.scenario(root, files, scenario)
        finally:
            if written:
                config.unlink()

    def scenario(self, root, files, scenario):
        for attempt in (1, 2, 3):
            try:
                self.starts(root, files, scenario)
                return
            except UnusableProfile:
                if attempt == 3:
                    raise Failure(f"{root.name}, {scenario}: BOLT wrote no usable profile") from None

    def starts(self, root, files, scenario):
        """One scenario from an empty cache, then from the one it left."""
        cache = Path(tempfile.mkdtemp(prefix="vlie-train-"))
        try:
            for start in ("cold", "warm"):
                began = monotonic()
                try:
                    getattr(self, scenario)(root, files, cache)
                except (Failure, OSError, subprocess.SubprocessError) as error:
                    raise Failure(f"{root.name}, {start} {scenario}: {error}") from error
                print(f"trained {root.name} {scenario} {start} {monotonic() - began:.1f}s",
                      flush=True)
        finally:
            shutil.rmtree(cache, ignore_errors=True)


    def run(self, names):
        """Trains on every project; the first failure ends the run."""
        workers = os.cpu_count() or 1 if self.parallel else 1
        pool = ThreadPoolExecutor(workers)
        try:
            for project in as_completed([pool.submit(self.project, name) for name in names]):
                project.result()
        finally:
            pool.shutdown(cancel_futures=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("list", "run"):
        command = commands.add_parser(name)
        if name == "run":
            command.add_argument("binary")
            command.add_argument("--profiles", type=Path)
            command.add_argument("--parallel", action="store_true")
            command.add_argument("--static-profile", type=Path)
            command.add_argument("--merge-fdata")
        command.add_argument("--bolt", action="store_true")
        command.add_argument("--half", action="store_true", help="every other project of each kind")
        command.add_argument("--language", choices=PROJECTS)
        command.add_argument("--project")
    args = parser.parse_args()
    try:
        names = selected(args.language, args.bolt, args.project, args.half)
        if args.command == "list":
            print("\n".join(names))
            return 0
        corpus = Path(os.environ.get("VLIE_PGO_CORPUS") or ROOT / "tests/.cache/check-corpus")
        trainer = Trainer(args.binary, corpus, args)
        trainer.run(names)
    except Failure as error:
        print(f"::error::pgo: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
