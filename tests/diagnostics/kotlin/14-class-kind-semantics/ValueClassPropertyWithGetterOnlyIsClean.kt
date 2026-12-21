//! expect: none
@JvmInline
value class Id(val v: Int) {
    val y: Int
        get() = v + 1
}
