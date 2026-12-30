//! verdict: kotlinc 2.5.0 reject h=1a8e7990efbd58bc INITIALIZER_TYPE_MISMATCH@10:41 INITIALIZER_TYPE_MISMATCH@11:51 INITIALIZER_TYPE_MISMATCH@13:45 INITIALIZER_TYPE_MISMATCH@18:41 INITIALIZER_TYPE_MISMATCH@19:51 INITIALIZER_TYPE_MISMATCH@21:45 INITIALIZER_TYPE_MISMATCH@27:45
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
