# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# What an agent reads first: the files and what they declare.
files = workspace.files()
{
    "total": files.total,
    "files": [
        {"path": f.path, "declares": [d.name for d in f.declarations()][:20]}
        for f in files.items[:25]
    ],
    "symbols": [s.target for s in workspace.symbols("Factory").items[:25]],
}
