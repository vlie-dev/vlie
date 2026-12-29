//! verdict: kotlinc 2.4.20 accept h=8da3208f71cf552f
//! tests: K03001 star-extension-of-another-file
//! expect: none
// ===== file: p/Sheet.kt =====
// MODULE: app ->
package p

class Sheet

fun Sheet.insert(rule: String): Int = rule.length
// ===== file: q/Use.kt =====
// MODULE: app ->
// A star import brings in an extension of the package's other file.
package q

import p.*

fun use(sheet: Sheet): Int = sheet.insert("a")

fun Sheet.bare(): Int = insert("a")
