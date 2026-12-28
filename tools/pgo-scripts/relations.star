# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# How the declarations of the file at `path` relate to the project.
[
    {
        "target": d.target,
        "hover": d.hover(),
        "refs": len(d.refs().items),
        "callers": len(d.callers().items) if d.kind in ("method", "function") else 0,
        "subtypes": len(d.subtypes().items) if d.kind in ("class", "interface") else 0,
        "supertypes": len(d.supertypes().items) if d.kind in ("class", "interface") else 0,
    }
    for d in workspace.file(path).declarations()[:3]
]
