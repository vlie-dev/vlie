//! expect: none
//! tests: K14024 getter-only
@JvmInline
value class Id(val v: Int) {
    val y: Int
        get() = v + 1
}
