//! tests: K14037 companion-delegate
//! expect: none
@JvmInline
value class Id(val v: Int) {
    companion object {
        val y by lazy { 1 }
    }
}
