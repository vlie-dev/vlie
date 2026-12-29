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
