//! language-version: 2.3
fun implicit(flag: Boolean) = if (flag) return else Unit //~ K20002 implicit-type
fun String.implicitExtension(flag: Boolean) = if (flag) return else Unit //~ K20002 implicit-type
