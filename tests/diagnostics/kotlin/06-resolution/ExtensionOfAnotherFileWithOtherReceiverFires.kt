//! verdict: kotlinc 2.4.20 reject h=a4938a9635427860 UNRESOLVED_REFERENCE_WRONG_RECEIVER@14:36
// ===== file: p/Sheet.kt =====
// MODULE: app ->
package p

class Sheet
class Rule

fun Rule.insert(rule: String): Int = rule.length
// ===== file: p/Use.kt =====
// MODULE: app ->
// The only extension of the name takes another receiver.
package p

fun use(sheet: Sheet): Int = sheet.insert("a") //~ K06011 extension-of-another-receiver
