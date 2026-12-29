//! verdict: kotlinc 2.4.20 accept h=c891e6b9d07b4bdc
//! tests: K12004 nullable-receiver-extension-call
//! expect: none
// Each access resolves to an extension whose receiver admits null.
val String?.sizeOrZero: Int get() = this?.length ?: 0
fun String?.present(): Boolean = this != null
infix fun String?.or(other: String): String = this ?: other

fun sameFileProperty(text: String?) = text.sizeOrZero
fun sameFileFunction(text: String?) = text.present()
fun sameFileInfix(text: String?) = text or "default"
fun stdlibTypeParameterReceiver(text: String?) = text.let { it }
