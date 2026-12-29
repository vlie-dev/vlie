//! verdict: kotlinc 2.4.20 accept h=700ed3b3cd4224d6
//! tests: K03001 dependency-module-import
//! expect: none
// ===== file: lib/Sheet.kt =====
// MODULE: lib ->
package lib

class Sheet

fun Sheet.shown(): Int = 1
// ===== file: app/Use.kt =====
// MODULE: app -> lib
// A module imports what a module it depends on declares.
package app

import lib.Sheet
import lib.shown

fun use(sheet: Sheet): Int = sheet.shown()
