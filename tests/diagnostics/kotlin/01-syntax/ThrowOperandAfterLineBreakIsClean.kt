//! tests: K01068 operand-after-line-break
//! verdict: kotlinc 2.4.20 accept h=7aea6a13695b37a9
//! expect: none
fun updateMovie(rowsUpdated: Long) {
    if (rowsUpdated == 0L) throw
        IllegalStateException("UPDATE on movies failed because optimistic lock version did not match")
}

fun fail(): Nothing {
    throw
        IllegalArgumentException("bad argument")
}

fun requireValue(value: String?): String = value ?: throw
    IllegalStateException("missing")

fun checkFlag(flag: Boolean): Int = when (flag) {
    true -> 1
    false -> throw
        IllegalStateException("false")
}

fun failWithComment(): Nothing {
    throw // explanation
        IllegalStateException("commented")
}
