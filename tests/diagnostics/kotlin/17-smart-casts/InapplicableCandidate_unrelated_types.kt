//! verdict: kotlinc 2.4.20 reject h=81ba6e0ea65380d3 ARGUMENT_TYPE_MISMATCH@9:44
open class W
class W1 : W()
class Other

fun want(w: W): W = w

fun unrelated(x: Any?): W? {
    if (x is W1 || x is Other) return want(x) //~ K11003 unrelated-types
    return null
}
