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
