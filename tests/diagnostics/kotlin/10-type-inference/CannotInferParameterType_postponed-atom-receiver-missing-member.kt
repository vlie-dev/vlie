//! tests: K10006 postponed-atom-receiver-missing-member
//! verdict: kotlinc 2.4.20 reject h=df15e4f70f7c1443 UNRESOLVED_REFERENCE@5:28
fun <T> withReceiver(body: MutableList<T>.() -> Int, produce: () -> T): Int = mutableListOf(produce()).body()
fun test() {
    withReceiver({ first().missing }, { "text" })
    //~^ K06004
}
