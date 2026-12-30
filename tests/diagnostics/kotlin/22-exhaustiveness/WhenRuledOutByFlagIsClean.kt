//! verdict: kotlinc 2.5.0 accept h=43680923e71411ba
//! tests: K22006 data-flow-flag
//! expect: none
//! language-version: 2.2
//! options: -Xdata-flow-based-exhaustiveness
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class Mode {
    FIRST,
    SECOND,
}

fun comparison(mode: Mode): Int {
    if (mode == Mode.FIRST) return 0
    return when (mode) {
        Mode.SECOND -> 1
    }
}
