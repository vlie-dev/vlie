//! expect: none
//! tests: K16003 class-property
//! tests: K16010 no-accessor
class Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

class Holder {
    val value: Int by Cell()
}
