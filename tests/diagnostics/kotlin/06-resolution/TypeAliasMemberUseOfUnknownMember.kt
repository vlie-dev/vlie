//! verdict: kotlinc 2.4.20 reject h=e244aaac19a90de4 UNRESOLVED_REFERENCE@7:30
package p

interface Callback { fun call(): Int }
typealias Handler = Callback

fun use(h: Handler): Int = h.missing()
//                         ^^^^^^^ K06004 unresolved-member
