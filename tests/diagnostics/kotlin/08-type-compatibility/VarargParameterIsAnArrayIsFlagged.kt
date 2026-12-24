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
