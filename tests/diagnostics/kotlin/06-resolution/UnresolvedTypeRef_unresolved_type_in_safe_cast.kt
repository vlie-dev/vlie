//! verdict: kotlinc 2.4.20 reject h=56c9e8bf2ec37669 UNRESOLVED_REFERENCE@7:19 UNRESOLVED_REFERENCE@9:12
//! tests: K06001 unresolved-type-in-safe-cast
// A safe cast to a type that doesn't resolve reports the type alone, and the
// rest of the body is still checked. Nor does a `null` initializer conflict with
// a declared type that doesn't resolve.
fun f(x: Any): Any? {
    val y = x as? Missing
    //            ^ K06001
    val z: AlsoMissing? = null
    //     ^ K06001
    return y ?: z
}
