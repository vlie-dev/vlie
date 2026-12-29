//! verdict: kotlinc 2.4.20 reject h=e5660d920326f75d UNRESOLVED_REFERENCE@5:29 UNRESOLVED_REFERENCE@7:29 UNRESOLVED_REFERENCE@10:19 UNRESOLVED_REFERENCE@13:16
//! tests: K10003 casts-to-an-unknown-type-are-of-unknown-type
// `as?` of a type that doesn't resolve has an unknown type, so nothing but the
// type itself is wrong.
val top: Any? get() = 1 as? Unknown
                         // ^^^^^^^ K06001
fun default(a: Any? = 1 as? Unknown) {}
                         // ^^^^^^^ K06001
fun body(x: Any) {
    val y = x as? Unknown
               // ^^^^^^^ K06001
    val z: Int = y
    println(y?.member)
}
