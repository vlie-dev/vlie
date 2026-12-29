//! tests: K06011 extension-of-another-file-in-the-package
//! verdict: kotlinc 2.4.20 accept h=fb0f6078c2cf5138
//! expect: none
// ===== file: p/Sheet.kt =====
// MODULE: app ->
// A call reaches an extension another file of the package declares, through
// an explicit and an implicit receiver.
package p

class Sheet

fun Sheet.insert(rule: String): Int = rule.length
// ===== file: p/Use.kt =====
// MODULE: app ->
package p

fun use(sheet: Sheet): Int = sheet.insert("a")

fun Sheet.bare(): Int = insert("a")

fun scoped(sheet: Sheet): Int = sheet.run { insert("b") }
