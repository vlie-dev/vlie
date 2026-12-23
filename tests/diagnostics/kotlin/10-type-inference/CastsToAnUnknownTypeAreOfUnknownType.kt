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
