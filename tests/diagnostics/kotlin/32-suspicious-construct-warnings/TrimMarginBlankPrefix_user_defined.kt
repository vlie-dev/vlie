//! tests: K32003 user-defined-callee
//! expect: none
fun String.trimMargin(prefix: String): Int = prefix.length

fun use(value: Any?) {}

fun clean(text: String) {
    use(text.trimMargin(" "))
    use("".trimMargin(""))
}
