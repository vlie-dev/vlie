# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Changes the name in the signature of a Java method of the file at `path`,
# with its overrides and callers, and checks the result.
members = [d for d in workspace.file(path).declarations() if d.kind == "method"]
member = members[index] if index < len(members) else fail("no such member")
tx.change_signature(member.target, name = member.name + "Changed")
len(tx.check().items)
