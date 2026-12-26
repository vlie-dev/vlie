#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Exercise the editor protocol guard against changes to the live surface."""

import importlib.util
import unittest
from pathlib import Path


spec = importlib.util.spec_from_file_location("guard", Path(__file__).with_name("check-editor-protocol.py"))
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)


class ProtocolGuard(unittest.TestCase):
    def setUp(self):
        paths = list(Path(guard.LSP).rglob("*.rs")) + [Path(path) for path in guard.RANGES if path.startswith(guard.SERVICE)]
        self.base = {path.as_posix(): path.read_text() for path in paths}
        self.version_path = guard.LSP + "protocol.rs"

    def test_wire_changes_require_a_bump(self):
        for path, old, new in [
            (guard.LSP + "debug.rs", '"vlie/syntaxTree"', '"vlie/tree"'),
            (guard.LSP + "commands.rs", '"vlie.sync"', '"vlie.refresh"'),
            (guard.LSP + "workspace/settings.rs", 'key: "telemetry"', 'key: "metrics"'),
            (guard.LSP + "text_search.rs", 'pub pattern: String', 'pub pattern: Vec<String>'),
            (guard.LSP + "sync.rs", '    Incomplete,', '    Partial,'),
            (guard.LSP + "protocol/initialization.rs", 'key: "jobs"', 'key: "threads"'),
            (guard.LSP + "actions.rs", 'ActionKind::QuickFix => "quickfix"', 'ActionKind::QuickFix => "quickFix"'),
            (guard.LSP + "actions.rs", '"arguments": [kind_name(kind)]', '"arguments": ["other"]'),
            (guard.LSP + "lenses.rs", '"vlie.showReferences"', '"vlie.showUsages"'),
            (guard.LSP + "lenses.rs", '"arguments": [uri.0.as_str(), lens["range"]["start"].clone(), locations]',
             '"arguments": [uri.0.as_str(), locations]'),
            (guard.LSP + "lenses.rs", 'serde_json::to_value(location).ok()', 'Some(Value::Null)'),
            (guard.LSP + "lenses.rs", 'let locations: Vec<Value>', 'let locations: Vec<String>'),
            (guard.SERVICE + "add_override.rs", 'ActionKind::Rewrite', 'ActionKind::QuickFix'),
            (guard.LSP + "server.rs", 'self.client_trust = options.trust', 'self.client_trust = vlie_project::TrustPolicy::UserList'),
            (guard.LSP + "resolve.rs", 'found.version == VERSION', 'found.version <= VERSION'),
            (guard.LSP + "resolve.rs", 'serde_json::to_value(self).ok()', 'Some(Value::Null)'),
            (guard.LSP + "uri.rs", '"vlie-lib";', '"vlie-source";'),
            (guard.SERVICE + "fixes/registry.rs", 'kinds.push(provider.kind())', 'kinds.push(ActionKind::QuickFix)'),
            (guard.SERVICE + "symbol.rs", 'pub key: SmolStr', 'pub key: u64'),
        ]:
            with self.subTest(path=path):
                changed = dict(self.base)
                self.assertIn(old, changed[path])
                changed[path] = changed[path].replace(old, new, 1)
                with self.assertRaisesRegex(ValueError, "Raise EDITOR_PROTOCOL"):
                    guard.check(self.base, changed)
                version = guard.VERSION.search(changed[self.version_path])
                changed[self.version_path] = guard.VERSION.sub(
                    f"pub const EDITOR_PROTOCOL: u32 = {int(version[1]) + 1};",
                    changed[self.version_path],
                )
                guard.check(self.base, changed)

    def test_every_range_marker_exists(self):
        # A missing marker silently widens or empties its range. A range
        # that ends at the test module may run to the end of the file.
        for path, ranges in guard.RANGES.items():
            source = self.base[path].split("\n#[cfg(test)]", 1)[0]
            for start, end in ranges:
                with self.subTest(path=path, start=start):
                    self.assertIn(start, source)
                    if end != "#[cfg(test)]":
                        self.assertIn(end, source[source.index(start) + len(start):])

    def test_new_custom_method_requires_a_bump(self):
        changed = dict(self.base)
        changed[guard.LSP + "new_request.rs"] = 'LspRequestMethod::Custom("vlie/newRequest")'
        with self.assertRaisesRegex(ValueError, "Raise EDITOR_PROTOCOL"):
            guard.check(self.base, changed)

    def test_version_cannot_decrease(self):
        changed = dict(self.base)
        changed[self.version_path] = guard.VERSION.sub("pub const EDITOR_PROTOCOL: u32 = 0;", changed[self.version_path])
        with self.assertRaisesRegex(ValueError, "Missing positive editor protocol version"):
            guard.check(self.base, changed)

    def test_standard_lsp_change_does_not_require_a_bump(self):
        changed = dict(self.base)
        changed[guard.LSP + "hover.rs"] = "fn standard_lsp_handler() {}"
        server = guard.LSP + "server.rs"
        changed[server] = changed[server].replace("position_encoding: Some(self.encoding.kind())", "position_encoding: None", 1)
        guard.check(self.base, changed)

    def test_lens_target_iteration_does_not_require_a_bump(self):
        # A shared target memo changes how locations are obtained, while
        # the command and its serialized locations are the same.
        changed = dict(self.base)
        path = guard.LSP + "lenses.rs"
        shared = """lens_targets_shared(db, symbol, kind)
        .iter()
        .filter_map(|&(file, range)|"""
        owned = """lens_targets(db, symbol, kind)
        .into_iter()
        .filter_map(|(file, range)|"""
        self.assertIn(shared, changed[path])
        changed[path] = changed[path].replace(shared, owned, 1)
        guard.check(changed, self.base)

    def test_documentation_change_does_not_require_a_bump(self):
        changed = dict(self.base)
        settings = guard.LSP + "workspace/settings.rs"
        changed[settings] = changed[settings].replace("/// How a build-file change reaches the project model.", "/// The project's sync policy.")
        guard.check(self.base, changed)


if __name__ == "__main__":
    unittest.main()
