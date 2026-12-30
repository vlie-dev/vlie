//! tests: K19003 function-bodies
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e3a6a0b492f29eac
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    constructor() {
        run { return }
    }

    val p: Int
        get() {
            run { return 1 }
        }

    var q: Int = 0
        set(value) {
            if (value > 0) return
            field = value
        }

    fun f() {
        return
    }
}
