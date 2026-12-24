//! verdict: kotlinc 2.4.20 reject h=8b09f5f25bf2873d INVISIBLE_REFERENCE@12:36
// ===== file: p/Sheet.kt =====
package p

class Sheet

private fun Sheet.hidden(): Int = 1
// ===== file: p/Use.kt =====
// Another file's private extension is the call's declaration, which the
// call can't access.
package p

fun use(sheet: Sheet): Int = sheet.hidden() //~ K04002 private-extension-of-another-file
