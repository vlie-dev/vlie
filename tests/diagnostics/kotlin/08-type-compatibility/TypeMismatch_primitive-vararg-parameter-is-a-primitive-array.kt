//! verdict: kotlinc 2.4.20 reject h=8b4f53e49b73239e INITIALIZER_TYPE_MISMATCH@3:16 INITIALIZER_TYPE_MISMATCH@9:21
fun primitive(vararg ns: Int) {
    val n: Int = ns
              // ^^ K08001 primitive-vararg-parameter-is-a-primitive-array
}

class Holder(vararg val chars: Char) {
    fun first() {
        val c: Char = chars
                   // ^^^^^ K08001 primitive-vararg-property-is-a-primitive-array
    }
}
