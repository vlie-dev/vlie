# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Check the Sublime Text package.

Sublime Text runs only inside its own application, so the plugin's handler
runs against stand-ins for the parts of `sublime` and `LSP.plugin` it uses.
"""

import ast
import importlib.util
import json
from pathlib import Path
import sys
import tomllib
import types
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]

PARAMS = {"title": "Change header", "key": "name", "label": "New name", "kind": "text",
          "default": "Old"}


class Response:
    def __init__(self, request_id, result):
        self.request_id, self.result = request_id, result


def load_plugin(window):
    sublime = types.ModuleType("sublime")
    sublime.active_window = lambda: window
    lsp = types.ModuleType("LSP.plugin")
    lsp.AbstractPlugin = object
    lsp.Response = Response
    lsp.register_plugin = lsp.unregister_plugin = lambda plugin: None
    spec = importlib.util.spec_from_file_location("vlie_sublime", ROOT / "plugin.py")
    module = importlib.util.module_from_spec(spec)
    modules = {"sublime": sublime, "LSP": types.ModuleType("LSP"), "LSP.plugin": lsp}
    with mock.patch.dict(sys.modules, modules):
        spec.loader.exec_module(module)
    return module


class SublimeClient(unittest.TestCase):
    def test_package(self):
        settings = json.loads((ROOT / "LSP-vlie.sublime-settings").read_text())
        self.assertEqual(settings["command"], ["vlie", "lsp"])
        self.assertTrue(settings["enabled"])
        self.assertIn("source.java", settings["selector"])
        commands = json.loads((ROOT / "LSP-vlie.sublime-commands").read_text())
        self.assertEqual(commands[0]["command"], "lsp_restart_server")
        metadata = json.loads((ROOT / "package.json").read_text())
        workspace = tomllib.loads((ROOT.parents[1] / "Cargo.toml").read_text())
        self.assertEqual(metadata["name"], "LSP-vlie")
        self.assertEqual(metadata["version"], workspace["workspace"]["package"]["version"])
        module = ast.parse((ROOT / "plugin.py").read_text())
        hooks = {fn.name for fn in module.body if isinstance(fn, ast.FunctionDef)}
        self.assertTrue({"plugin_loaded", "plugin_unloaded"} <= hooks)


class InputRequest(unittest.TestCase):
    def ask(self, params):
        """Run the handler; return the session and the panel's arguments."""
        window, session = mock.Mock(), mock.Mock()
        plugin = load_plugin(window).VliePlugin()
        plugin.weaksession = lambda: session
        plugin.m_vlie_inputRequest(params, 7)
        return session, window.show_input_panel.call_args.args

    def replied(self, session):
        response = session.send_response.call_args.args[0]
        return response.request_id, response.result

    def test_the_client_declares_the_capability(self):
        settings = json.loads((ROOT / "LSP-vlie.sublime-settings").read_text())
        self.assertIs(settings["experimental_capabilities"]["vlieInputRequest"], True)

    def test_the_panel_starts_with_the_default_and_answers(self):
        session, (caption, initial, done, _, _) = self.ask(PARAMS)
        self.assertEqual((caption, initial), ("Change header: New name", "Old"))
        session.send_response.assert_not_called()
        done("New")
        self.assertEqual(self.replied(session), (7, "New"))

    def test_a_dismissed_panel_answers_null(self):
        params = {key: value for key, value in PARAMS.items() if key != "default"}
        session, (_, initial, _, _, cancel) = self.ask(params)
        self.assertEqual(initial, "")
        cancel()
        self.assertEqual(self.replied(session), (7, None))

    def test_a_request_without_a_session_asks_nothing(self):
        window = mock.Mock()
        plugin = load_plugin(window).VliePlugin()
        plugin.weaksession = lambda: None
        plugin.m_vlie_inputRequest(PARAMS, 7)
        window.show_input_panel.assert_not_called()


if __name__ == "__main__":
    unittest.main()
