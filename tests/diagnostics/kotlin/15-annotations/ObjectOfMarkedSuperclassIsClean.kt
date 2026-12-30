//! tests: K15001 named-object-receiver
//! verdict: kotlinc 2.5.0 reject h=861642809d8e9e37 OPT_IN_USAGE_ERROR@37:33 OPT_IN_USAGE_ERROR@40:33 OPT_IN_USAGE_ERROR@43:36 OPT_IN_USAGE_ERROR@46:36
@RequiresOptIn
annotation class Marker

@Marker
open class Base {
    val p: Int = 1
    fun f(): Int = 1
}

@OptIn(Marker::class)
object Single : Base()

class Host {
    @OptIn(Marker::class)
    companion object : Base()
}

fun ofObject(): Int = Single.f() + Single.p + with(Single) { f() + p }

fun ofCompanion(): Int = Host.f() + Host.p + Host.Companion.p

open class Plain {
    val q: Int = 1
    fun g(): Int = 1
}

@Marker
object MarkedSingle : Plain()

class MarkedHost {
    @Marker
    companion object : Plain()
}

fun callOfMarkedObject(): Int = MarkedSingle.g()
//                              ^^^^^^^^^^^^^^^^ K15001 named-object-receiver

fun readOfMarkedObject(): Int = MarkedSingle.q
//                              ^^^^^^^^^^^^^^ K15001 named-object-receiver

fun callOfMarkedCompanion(): Int = MarkedHost.g()
//                                 ^^^^^^^^^^^^^^ K15001 named-object-receiver

fun readOfMarkedCompanion(): Int = MarkedHost.q
//                                 ^^^^^^^^^^^^ K15001 named-object-receiver
