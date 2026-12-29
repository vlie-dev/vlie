//! tests: K15001 dispatch-receiver-opt-in
//! verdict: kotlinc 2.4.20 reject h=aa37f0b721bad713 OPT_IN_USAGE_ERROR@32:30 OPT_IN_USAGE_ERROR@33:12 OPT_IN_USAGE_ERROR@33:30 OPT_IN_USAGE_ERROR@38:30 OPT_IN_USAGE_ERROR@39:12 OPT_IN_USAGE_ERROR@39:17 OPT_IN_USAGE_ERROR@40:9 OPT_IN_USAGE_ERROR@40:23 OPT_IN_USAGE_ERROR@40:41
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class InternalPluginApi

interface PublicCompilation {
    val name: String
    fun compile(): Int
    fun String.extOp(): Int
}

@InternalPluginApi
abstract class DecoratedCompilation : PublicCompilation {
    override val name: String = "main"
    override fun compile(): Int = 1
    override fun String.extOp(): Int = length
}

@OptIn(InternalPluginApi::class)
class StandardCompilation : DecoratedCompilation(), PublicCompilation

fun usePublicExplicit(pub: StandardCompilation): Int {
    return pub.name.length + pub.compile()
}

fun usePublicImplicit(pub: StandardCompilation): Int {
    return with(pub) {
        name.length + compile() + "abc".extOp()
    }
}

fun useInternalExplicit(dec: DecoratedCompilation): Int {
    return dec.name.length + dec.compile()
        // ^^^^^^^^ K15001
        //                   ^^^^^^^^^^^^^ K15001
}

fun useInternalImplicit(dec: DecoratedCompilation): Int {
    return with(dec) {
        name.length + compile() + "abc".extOp()
     // ^^^^ K15001
                   // ^^^^^^^^^ K15001
                               // ^^^^^^^^^^^^^ K15001
    }
}
