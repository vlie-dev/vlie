# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Replace only the resolved call sites of the selected deprecated method.
def main(ctx, args):
    method = args.target
    if method.kind not in ["method", "function"] or not any([a.target in ["java.lang.Deprecated", "kotlin.Deprecated"] for a in method.annotations]):
        fail("target must be a deprecated method or function")
    callers = method.callers(limit = 10000)
    if callers.truncated:
        fail("too many callers to replace in one transform")
    for caller in callers.items:
        if caller.truncated:
            fail("too many sites to replace in one transform")
        for site in caller.sites:
            ctx.edits.replace(site, args.replacement)
    return ctx.edits
