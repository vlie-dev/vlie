//! verdict: kotlinc 2.4.20 reject h=4913ece19f57c190 UNRESOLVED_REFERENCE_WRONG_RECEIVER@12:12
// A safe property access through a receiver that the only extension of the
// name doesn't take.
package p

class Sheet
class Rule

val Rule.weight: Int get() = 1

fun use(maybe: Sheet?) {
    maybe?.weight //~ K06011 extension-of-another-receiver
}
