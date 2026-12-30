//! tests: K17002 nullable-when-subject
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=12e54377a2c653d2
class SubjectReader {
    val value: String? get() = null
}

fun subject(r: SubjectReader): Int {
    if (r.value != null) {
        return when (r.value) {
            "x" -> 1
            null -> 2
            else -> 0
        }
    }
    return 0
}
