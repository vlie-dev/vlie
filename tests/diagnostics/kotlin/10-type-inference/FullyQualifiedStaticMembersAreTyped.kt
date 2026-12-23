// A fully qualified class name reaches the class's static members, unless a
// value named like the package's first segment hides the package.
class Hiding {
    val lang: Holder = Holder()
}
class Holder {
    val Integer: Int = 1
}
fun qualified() {
    val a: java.math.BigDecimal? = java.math.BigDecimal.ONE
    val b: Int = java.lang.Integer.MAX_VALUE
    val c: java.math.BigDecimal = -java.math.BigDecimal.ONE
    val d: String = java.lang.Integer.MAX_VALUE
                 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^ K08001 initializer-type
}
fun hidden(java: Hiding) {
    val a: Int = java.lang.Integer
}
