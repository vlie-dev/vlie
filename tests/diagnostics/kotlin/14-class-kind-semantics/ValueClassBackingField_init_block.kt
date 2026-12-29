//! expect: none
//! tests: K14024 init-block
@JvmInline
value class Id(val v: Int) {
    init {
        println(v)
    }
}
