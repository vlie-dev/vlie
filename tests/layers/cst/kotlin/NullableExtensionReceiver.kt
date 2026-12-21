val String?.sizeOrZero: Int get() = this?.length ?: 0
val kotlin.String? .isAbsent: Boolean get() = this == null
fun String?.present() = this != null
val String.size: Int get() = length
