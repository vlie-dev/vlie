//! tests: K32003 unsuppressed-sibling
fun use(value: Any?) {}

fun hidden(text: String) {
    @Suppress("TRIM_MARGIN_BLANK_PREFIX")
    val a = text.trimMargin(" ")
    use(a)
    use(text.trimMargin(" ")) //~ K32003 unsuppressed-sibling
}
