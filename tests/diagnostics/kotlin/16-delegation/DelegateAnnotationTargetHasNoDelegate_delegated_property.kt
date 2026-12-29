//! expect: none
//! tests: K16004 delegated-property
annotation class MyAnno
class Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

class Holder {
    @delegate:MyAnno
    val value: Int by Cell()
}
