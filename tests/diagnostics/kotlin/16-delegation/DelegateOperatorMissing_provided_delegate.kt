//! tests: K16006 provided-delegate
//! tests: K16007 provided-delegate
object Broken

object Provider {
    operator fun provideDelegate(thisRef: Any?, property: Any?): Broken = Broken
}

class Holder {
    val member: Int by Provider //~ K16007
}

fun use() {
    val local: Int by Provider //~ K16006
}
