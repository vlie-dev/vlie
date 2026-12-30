//! verdict: kotlinc 2.4.20 reject h=1a8e7990efbd58bc INITIALIZER_TYPE_MISMATCH@10:39 INITIALIZER_TYPE_MISMATCH@11:49 INITIALIZER_TYPE_MISMATCH@13:43 UNSUPPORTED_FEATURE@18:15 INITIALIZER_TYPE_MISMATCH@18:39 UNSUPPORTED_FEATURE@19:15 INITIALIZER_TYPE_MISMATCH@19:49 UNSUPPORTED_FEATURE@20:10 UNSUPPORTED_FEATURE@21:19 INITIALIZER_TYPE_MISMATCH@21:43 UNSUPPORTED_FEATURE@26:15 INITIALIZER_TYPE_MISMATCH@27:43
//! tests: K10006 destructuring-lambda-components-mismatch
// Components bound by destructuring lambdas carry their real type, so
// assigning an Int component to a String is rejected in every form.
// kotlinc 2.4.20 reports INITIALIZER_TYPE_MISMATCH on the same lines under
// -Xname-based-destructuring=only-syntax.
fun consume(block: (Pair<Int, Int>) -> Unit) {}

fun parenForms(pairs: List<Pair<Int, Int>>) {
    consume { (a, b) -> val s: String = a } //~ K08001
    consume { (a: Int, b: Int) -> val s: String = b } //~ K08001
    for ((left, right) in pairs) {
        consume { (x, y) -> val s: String = left } //~ K08001
    }
}

fun bracketForms(pairs: List<Pair<Int, Int>>) {
    consume { [a, b] -> val s: String = a } //~ K08001
    consume { [a: Int, b: Int] -> val s: String = b } //~ K08001
    for ([left, right] in pairs) {
        consume { [x, y] -> val s: String = left } //~ K08001
    }
}

fun nestedForms() {
    consume { [a, b] ->
        consume { (c, d) -> val s: String = a } //~ K08001
    }
}
