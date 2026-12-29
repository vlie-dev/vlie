//! tests: K06011 common-extension-used-from-refining-source-set
//! verdict: kotlinc 2.4.20 accept h=7a54ab15769953d7
//! expect: none
// ===== file: p/Sheet.kt =====
// MODULE: commonMain ->
package p

class Sheet

expect fun Sheet.tryInsert(rule: String, index: Int): Int

internal fun Sheet.styled(rule: String): Int = tryInsert(rule, 0)
// ===== file: p/Sheet.jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
// The actual declaration's file has a private function of the name with
// another shape; a call with the extension's receiver and arguments binds
// the extension.
package p

actual fun Sheet.tryInsert(rule: String, index: Int): Int = tryInsert(rule, index.toLong())

private fun tryInsert(rule: String, index: Long): Int = rule.length + index.toInt()

fun Sheet.direct(): Int = tryInsert("a", 1) + this.tryInsert("b", 2) + styled("c")

fun scoped(sheet: Sheet): Int = sheet.run { tryInsert(":root", 0) }
