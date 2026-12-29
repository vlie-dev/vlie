//! tests: K16014 set-value-arity
//! tests: K16016 set-value-arity
class ShortSetter {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    fun setValue(thisRef: Any?) {}
}

class Holder {
    var member: Int by ShortSetter() //~ K16016
}

fun use() {
    var local: Int by ShortSetter() //~ K16014
}
