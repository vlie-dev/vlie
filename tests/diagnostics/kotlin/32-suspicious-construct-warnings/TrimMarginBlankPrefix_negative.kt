//! tests: K32003 non-blank-or-non-literal-prefix
//! expect: none
const val BLANK = " "
val prefix = " "

fun use(value: Any?) {}

fun clean(text: String, margin: String) {
    use(text.trimMargin())
    use(text.trimMargin("|"))
    use(text.trimMargin(">>"))
    use(text.trimMargin(margin))
    use(text.trimMargin(prefix))
    use(text.trimMargin(BLANK))
    use(text.trimMargin("$margin"))
    use(text.trimIndent())
    use(text.trimMargin("\u0085"))
    use(text.trimMargin(" " + " "))
}
