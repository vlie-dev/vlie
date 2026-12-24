//! verdict: kotlinc 2.4.20 reject h=75d78822032a272f UNRESOLVED_REFERENCE_WRONG_RECEIVER@13:12 UNRESOLVED_REFERENCE_WRONG_RECEIVER@14:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@15:5
// A safe call, an infix call and an index through a receiver that the
// only extension of the name doesn't take.
package p

class Sheet
class Rule

fun Rule.insert(rule: String): Int = rule.length
infix fun Rule.after(count: Int): Int = count
operator fun Rule.get(index: Int): Int = index

fun use(sheet: Sheet, maybe: Sheet?) {
    maybe?.insert("a") //~ K06011 extension-of-another-receiver
    sheet after 1 //~ K06011 extension-of-another-receiver
    sheet[1] //~ K06011 extension-of-another-receiver
}
