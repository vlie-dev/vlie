//! tests: K18002 step-with-parameter
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    operator fun inc(column: String): C = this
}
