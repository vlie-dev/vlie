//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f43b395ad6c0a293
//! tests: K16015 free-set-value-result
//! tests: K16017 free-set-value-result
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int): Int = value
}

class Holder {
    var member by Cell
}

fun local() {
    var local by Cell
    local = local + 1
}
