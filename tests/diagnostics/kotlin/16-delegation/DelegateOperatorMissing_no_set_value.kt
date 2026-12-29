//! tests: K16006 no-set-value
//! tests: K16007 no-set-value
class ReadOnly {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

class Holder {
    var member: Int by ReadOnly() //~ K16007
}

fun use() {
    var local: Int by ReadOnly() //~ K16006
}
