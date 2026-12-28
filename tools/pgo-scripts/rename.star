# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Renames a member of the file at `path` and checks the result.
members = [d for d in workspace.file(path).declarations() if d.kind in ("method", "function")]
member = members[index] if index < len(members) else fail("no such member")
tx.rename_symbol(member.target, member.name + "Renamed")
len(tx.check().items)
