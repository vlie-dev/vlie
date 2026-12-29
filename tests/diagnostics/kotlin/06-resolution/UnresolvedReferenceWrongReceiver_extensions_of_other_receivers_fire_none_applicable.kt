//! tests: K06011 extensions-of-other-receivers-fire-none-applicable
//! verdict: kotlinc 2.4.20 reject h=aced2626cdc20dba NONE_APPLICABLE@25:11 NONE_APPLICABLE@26:11
// ===== file: q/Rule.kt =====
package q

class Other

fun Other.two(rule: String): Int = rule.length
// ===== file: p/Rule.kt =====
package p

class Sheet
class Rule

fun Rule.dup(rule: String): Int = rule.length
fun Long.dup(rule: String): Int = rule.length
fun Rule.two(rule: String): Int = rule.length
// ===== file: p/Use.kt =====
// Two extensions of each name take other receivers, both in the package or
// one in it and one through a named import: none of them applies.
package p

import q.two

fun use(sheet: Sheet) {
    sheet.dup("a") //~ K11003 extensions-of-other-receivers
    sheet.two("a") //~ K11003 extensions-of-other-receivers
}
