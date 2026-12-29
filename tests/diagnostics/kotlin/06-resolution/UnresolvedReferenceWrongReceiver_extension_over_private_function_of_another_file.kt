//! tests: K06011 extension-over-private-function-of-another-file
//! verdict: kotlinc 2.4.20 accept h=1daa3180b9d07d31
//! expect: none
// ===== file: p/Sheet.kt =====
// MODULE: app ->
package p

class Sheet

fun Sheet.insert(rule: String): Int = rule.length
// ===== file: p/Other.kt =====
// MODULE: app ->
// A function private to this file takes no call from another file while an
// extension of the name fits it.
package p

private fun insert(rule: String, index: Int): Int = index + rule.length
// ===== file: p/Use.kt =====
// MODULE: app ->
package p

fun use(sheet: Sheet): Int = sheet.insert("a")

fun Sheet.bare(): Int = insert("a")
