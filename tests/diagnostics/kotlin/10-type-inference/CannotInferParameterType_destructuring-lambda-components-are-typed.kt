//! verdict: kotlinc 2.4.20 reject h=2dceb8e7555ef882 UNSUPPORTED_FEATURE@22:15 UNSUPPORTED_FEATURE@23:15 UNSUPPORTED_FEATURE@24:10 UNSUPPORTED_FEATURE@25:19 UNSUPPORTED_FEATURE@30:15
//! tests: K10006 destructuring-lambda-components-are-typed
//! expect: none
// Names bound by destructuring lambdas, in both the paren and the bracket
// form, resolve to their component types: typed and untyped components,
// nested lambdas, and captures from an enclosing destructuring `for`.
// kotlinc 2.4.20 accepts this file under -Xname-based-destructuring=only-syntax
// with no diagnostics. At its default level 2.4 it reports UNSUPPORTED_FEATURE
// on the bracket forms; Vlie defaults to Kotlin 2.5 where bracket destructuring
// is enabled.
fun consume(block: (Pair<Int, Int>) -> Unit) {}

fun parenForms(pairs: List<Pair<Int, Int>>) {
    consume { (a, b) -> println(a + b) }
    consume { (a: Int, b: Int) -> println(a + b) }
    for ((left, right) in pairs) {
        consume { (x, y) -> println(x + y + left + right) }
    }
}

fun bracketForms(pairs: List<Pair<Int, Int>>) {
    consume { [a, b] -> println(a + b) }
    consume { [a: Int, b: Int] -> println(a + b) }
    for ([left, right] in pairs) {
        consume { [x, y] -> println(x + y + left + right) }
    }
}

fun nestedForms() {
    consume { [a, b] ->
        consume { (c, d) -> println(a + b + c + d) }
    }
}
