//! tests: K50001 off-in-excluded-file
//! lint-exclude: src/test/**
// ===== file: src/main/kotlin/lib/Lib.kt =====
package lib

class Helper

// ===== file: src/test/kotlin/app/Excluded.kt =====
package app

import lib.Helper

val flag: Boolean = 1
//~^ K08001
