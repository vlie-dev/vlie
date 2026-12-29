//! tests: K14024 companion-property
//! expect: none
@JvmInline
value class Id(val v: Int) {
    companion object {
        val y = 1
    }
}
