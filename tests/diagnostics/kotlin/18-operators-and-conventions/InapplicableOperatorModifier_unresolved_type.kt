//! tests: K18002 unresolved-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun plus(o: Missing): V = this //~ K06001 unresolved-type-in-param-and-return
    operator fun getValue(a: Any?, p: Absent) = 1 //~ K06001 unresolved-type-in-param-and-return
}
