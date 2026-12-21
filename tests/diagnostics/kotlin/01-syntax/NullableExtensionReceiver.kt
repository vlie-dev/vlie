//! expect: none
val String?.sizeOrZero: Int get() = this?.length ?: 0
fun count(text: String?) = text.sizeOrZero
