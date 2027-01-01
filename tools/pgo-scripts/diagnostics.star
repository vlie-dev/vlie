# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# The problems of the file at `path` and the fixes offered for them.
file = workspace.file(path)
[
    {"code": d.code, "message": d.message, "codeActions": [f.id for f in file.code_actions(d)]}
    for d in file.diagnostics()[:10]
]
