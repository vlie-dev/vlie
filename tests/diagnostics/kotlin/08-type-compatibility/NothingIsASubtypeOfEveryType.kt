// An expression of type `Nothing` stands wherever a value is expected, and adds
// nothing to the type of a branch beside it.
fun fail(): Nothing = throw Exception()
fun values(c: String?) {
    val a: Int = error("")
    val b: Int = fail()
    val d: String = c ?: error("")
    val e: Int = c?.length ?: fail()
    val f: Int = if (c == null) error("") else 1
    val g: String? = fail()
}
fun mismatches(c: String?) {
    val a: Int = c ?: fail()
              // ^^^^^^^^^^^ K08001 initializer-type
}
