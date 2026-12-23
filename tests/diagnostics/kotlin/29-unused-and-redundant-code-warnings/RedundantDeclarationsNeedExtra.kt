//! tests: K29005 needs-extra
//! expect: none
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
