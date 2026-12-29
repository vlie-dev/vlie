//! tests: K50001 off-by-path-override
//! tests: K29001 on-by-path-override
//! lint-override: src/test/** kotlin/unused=off K29001=warning
//! lint-override: src/main/** K29001=off
// ===== file: src/main/kotlin/lib/Lib.kt =====
package lib

class Helper

// ===== file: src/test/kotlin/app/Overridden.kt =====
package app

import lib.Helper

fun run() {
    val count = 1
    //~^ K29001 on-by-path-override
}
