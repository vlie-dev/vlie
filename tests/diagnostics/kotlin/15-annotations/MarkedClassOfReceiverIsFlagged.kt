//! tests: K15001 receiver-class-marker
//! verdict: kotlinc 2.4.20 reject h=dfb82744b4e9cd71 OPT_IN_USAGE_ERROR@19:43 OPT_IN_USAGE_ERROR@23:24 OPT_IN_USAGE_ERROR@24:12 OPT_IN_USAGE_ERROR@28:37 OPT_IN_USAGE_ERROR@28:60
@RequiresOptIn
annotation class Marker

open class Base {
    fun run(): Int = 1
}

@Marker
class Marked : Base()

@OptIn(Marker::class)
typealias MarkedAlias = Marked

@OptIn(Marker::class)
class Holder(val marked: Marked, val aliased: MarkedAlias)

fun ofClass(holder: Holder): Int = holder.marked.run()
//                                 ^^^^^^^^^^^^^^^^^^^ K15001 receiver-class-marker

fun ofLocal(holder: Holder): Int {
    val local = holder.marked
    return local.run()
    //     ^^^^^^^^^^^ K15001 receiver-class-marker
}

fun implicit(holder: Holder): Int = with(holder.aliased) { run() }
//                                                         ^^^^^ K15001 receiver-class-marker
