//! tests: K10003 postponed-call-atoms-unresolved-member
//! verdict: kotlinc 2.4.20 reject h=11eb9479796c6631 UNRESOLVED_REFERENCE@6:22
fun <T> nested(block: (T) -> Int): MutableList<T> = mutableListOf()
fun <T> fill(items: MutableList<T>, value: () -> T): T = value().also { items.add(it) }
fun test() {
    fill(nested { it.missing }) { "text" }
    //~^ K06004
}
