external class ExternalClass {
    fun member(value: Int): String

    class Nested {
        fun nested(value: String): Int
    }
}

external object ExternalObject {
    fun value(): Int
}
