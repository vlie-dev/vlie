fun use(value: Any?) {}

fun blank(text: String, maybe: String?) {
    use("".trimMargin(" ")) //~ K32003 blank-literal-prefix
    use(text.trimMargin("")) //~ K32003 blank-literal-prefix
    use("".trimMargin("\t\n")) //~ K32003 blank-literal-prefix
    use("".trimMargin("\u001C")) //~ K32003 blank-literal-prefix
    use("".trimMargin("\u00A0")) //~ K32003 blank-literal-prefix
    use(maybe?.trimMargin(" ")) //~ K32003 safe-call
    with(text) { use(trimMargin(" ")) } //~ K32003 implicit-receiver-call
    use("".trimMargin("""

    """)) //~^^ K32003 blank-literal-prefix
}
