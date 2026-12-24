//! verdict: kotlinc 2.4.20 reject h=e8109c975b94ee7e UNRESOLVED_REFERENCE@9:11 UNRESOLVED_REFERENCE@10:11 UNRESOLVED_REFERENCE@11:11
// The default imports' extensions of these names all take other
// receivers, and kotlinc skips a default import whose receiver doesn't fit:
// the name itself is unresolved.
package p

class Sheet

fun use(sheet: Sheet) {
    sheet.map { 1 } //~ K06004 default-import-of-another-receiver
    sheet.trim() //~ K06004 default-import-of-another-receiver
    sheet.lines() //~ K06004 default-import-of-another-receiver
}
