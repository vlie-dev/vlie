//! expect: none
@JvmInline
value class Id(val v: Int) {
    init {
        println(v)
    }
}
