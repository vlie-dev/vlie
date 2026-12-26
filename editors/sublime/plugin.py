# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Register Vlie with Sublime Text's LSP package."""

import sublime
from LSP.plugin import AbstractPlugin, Response, register_plugin, unregister_plugin


class VliePlugin(AbstractPlugin):
    @classmethod
    def name(cls):
        return "vlie"

    @classmethod
    def configuration(cls):
        basename = "LSP-vlie.sublime-settings"
        return sublime.load_settings(basename), "Packages/LSP-vlie/" + basename

    def m_vlie_inputRequest(self, params, request_id):
        """Ask for one value a refactoring needs, `null` for a dismissed input."""
        session = self.weaksession()
        if session is None:
            return

        def reply(value):
            session.send_response(Response(request_id, value))

        window = sublime.active_window()
        window.show_input_panel(
            "{}: {}".format(params["title"], params["label"]),
            params.get("default", ""),
            reply,
            None,
            lambda: reply(None),
        )


def plugin_loaded():
    register_plugin(VliePlugin)


def plugin_unloaded():
    unregister_plugin(VliePlugin)
