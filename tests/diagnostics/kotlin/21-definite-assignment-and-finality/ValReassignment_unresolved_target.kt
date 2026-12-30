//! tests: K21002 unresolved-target
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// Nothing resolves what the writes target.
fun write(m: Missing) { //~ K06001
    m.size = 1
    unknownName.size = 2 //~ K06004
}
