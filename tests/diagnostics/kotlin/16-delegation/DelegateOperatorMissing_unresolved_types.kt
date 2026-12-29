//! tests: K16006 unresolved-types
//! tests: K16007 unresolved-types
//! tests: K16014 unresolved-types
//! tests: K16015 unresolved-types
//! tests: K16016 unresolved-types
//! tests: K16017 unresolved-types
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

class Holder {
    val first: Int by missing() //~ K06004
    val second: Missing by Cell //~ K06001
}

fun use() {
    val first: Int by missing() //~ K06004
    val second: Missing by Cell //~ K06001
}
