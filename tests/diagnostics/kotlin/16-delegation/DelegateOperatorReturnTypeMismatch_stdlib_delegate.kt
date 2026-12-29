//! tests: K16015 stdlib-delegate
//! tests: K16017 stdlib-delegate
operator fun Int.getValue(thisRef: Any?, property: Any?): Int = this

class Holder {
    val member: String by 1 //~ K16017
}

fun use() {
    val local: String by 1 //~ K16015
}
