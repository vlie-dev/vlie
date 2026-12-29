//! tests: K20001 throw-of-unresolved
//! at: K06004@6:11
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun value(): Int {
    throw gone()
}
