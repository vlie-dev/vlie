//! tests: K29006 needs-extra
//! tests: K29005 needs-extra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=30f60dbefd4ca33e
interface Service {
    fun stop(): Unit
}

fun block(): Unit {
}

class Holder {
    var count: Int = 1
        set(value: Int) {
            field = value - 1
        }
}
