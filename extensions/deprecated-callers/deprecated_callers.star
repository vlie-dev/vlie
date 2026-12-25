# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Lists the callers of every method and function marked `@Deprecated`.

CALLABLE = ["method", "function", "constructor"]

# What the annotation names, not how it is written: a type of the workspace
# that is also called `Deprecated` is another annotation.
DEPRECATED = ["java.lang.Deprecated", "kotlin.Deprecated"]

def is_deprecated(declaration):
    return any([a.target in DEPRECATED for a in declaration.annotations])

def caller(call):
    return {
        "name": call.declaration.name,
        "target": call.declaration.target,
        "sites": call.sites,
        "total": call.total,
        "truncated": call.truncated,
    }

def deprecated_method(declaration, limit):
    callers = declaration.callers(limit = limit)
    return {
        "name": declaration.name,
        "target": declaration.target,
        "location": declaration.location,
        "callers": [caller(call) for call in callers.items],
        "total": callers.total,
        "truncated": callers.truncated,
    }

def main(args):
    files = workspace.files(args.files, limit = args.limit)
    if files.truncated:
        print("searched %d of %d files; raise `limit`" % (len(files.items), files.total))
    return [
        deprecated_method(declaration, args.limit)
        for file in files.items
        for declaration in file.declarations()
        if declaration.kind in CALLABLE and is_deprecated(declaration)
    ]
