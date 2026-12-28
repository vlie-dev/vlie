//! tests: K50001 suppressed-by-foreign-names
// ===== file: lib/Lib.kt =====
package lib

class Helper

// ===== file: app/WrongForms.kt =====
@file:Suppress("detekt:invented:UnusedImport", "unused_import")
package app

import lib.Helper
//~^ K50001

fun wrongForms(): Int = 7
