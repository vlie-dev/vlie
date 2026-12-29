//! verdict: kotlinc 2.4.20 accept h=514b12fd60a2aa5c
//! tests: K03001 extension-of-another-file
//! expect: none
// ===== file: p/Sheet.kt =====
// MODULE: app ->
package p

class Sheet

fun Sheet.insert(rule: String): Int = rule.length
// ===== file: p/Other.kt =====
// MODULE: app ->
package p

private fun insert(rule: String, index: Int): Int = index + rule.length
// ===== file: q/Use.kt =====
// MODULE: app ->
// A named import brings in the extension, and the private function of the
// name in another file stays out of the call.
package q

import p.Sheet
import p.insert

fun use(sheet: Sheet): Int = sheet.insert("a")

fun Sheet.bare(): Int = insert("a")
