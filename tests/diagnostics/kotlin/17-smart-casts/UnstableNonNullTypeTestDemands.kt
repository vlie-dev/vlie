//! tests: K17001 declared-type-suffices
//! tests: K17007 declared-type-suffices
//! verdict: kotlinc 2.4.20 reject h=5e1268e1d630e588 SMARTCAST_IMPOSSIBLE@20:23 SMARTCAST_IMPOSSIBLE@23:40 INITIALIZER_TYPE_MISMATCH@27:27 SMARTCAST_IMPOSSIBLE@37:35
// An unstable non-null property guarded by a type test stays silent where the
// declared type suffices, and reports its stability code when a call overload,
// call argument, field access, or typed initializer requires the tested type.
open class Base {
    fun f() {}
}

class Sub : Base() {
    fun f(n: Int) {}
}

fun takesString(s: String) {}
fun takesAny(a: Any) {}

class Demands(var p: Base, var any: Any) {
    fun test() {
        if (p is Sub) p.f(1)
                   // ^ K17001 non-null-type-test
        if (p is Sub) p.f()
        if (any is String) takesString(any)
                                    // ^ K17001 non-null-type-test
        if (any is String) takesAny(any)
        if (any is String) {
            val s: String = any
                         // ^ K17001 non-null-type-test
            val a: Any = any
            println(s)
            println(a)
        }
    }
}

fun binaryPair(p: Pair<Any, Int>): Int {
    if (p.first is String) return p.first.length
                               // ^ K17007 non-null-type-test
    return 0
}

fun binaryPairNearMiss(p: Pair<Any, Int>): Any = if (p.first is String) p.first else 0
