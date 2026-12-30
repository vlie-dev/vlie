//! tests: K21003 unresolved-target
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun add() {
    unknownCall() += 1 //~ K06004
}
