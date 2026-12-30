//! verdict: kotlinc 2.4.20 reject h=d4b808b473a4f162 UNRESOLVED_REFERENCE@5:23 UNRESOLVED_REFERENCE@14:15 UNRESOLVED_REFERENCE@19:11
//! tests: K11002 unknown-receiver-ignores-plain-function
package p

class Holder(val box: Missing)
//~^ K06001

fun nanos(e: String): Int = 1

class User {
    fun nanos(e: String, n: Int): Int = 1

    fun read(h: Holder) {
        h.box.nanos()
    }
}

fun read(h: Holder) {
    h.box.nanos()
}
