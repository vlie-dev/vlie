# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Register Vlie with Sublime Text's LSP package."""

import sublime
from LSP.plugin import AbstractPlugin, register_plugin, unregister_plugin


class VliePlugin(AbstractPlugin):
    @classmethod
    def name(cls):
        return "vlie"

    @classmethod
    def configuration(cls):
        basename = "LSP-vlie.sublime-settings"
        return sublime.load_settings(basename), "Packages/LSP-vlie/" + basename


def plugin_loaded():
    register_plugin(VliePlugin)


def plugin_unloaded():
    unregister_plugin(VliePlugin)
