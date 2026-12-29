//! tests: K21001 type-cycle-read
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A property whose type depends on itself reports the cycle alone.
class Cycle {
    val text = "prefix" + text //~ K10001
}
