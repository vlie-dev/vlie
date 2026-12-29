//! tests: K11003 explicit-type-arguments-type-a-lambda
//! verdict: kotlinc 2.4.20 reject h=de13322f673e5b53 CANNOT_INFER_PARAMETER_TYPE@20:5 CANNOT_INFER_PARAMETER_TYPE@20:17
fun <T> transform(block: (T) -> Int) {}
fun <T> Int.extended(block: (T) -> Int) {}
fun <A, B> both(first: (A) -> Unit, second: (B) -> Unit) {}

class Box<T>(val read: (T) -> Int) {
    fun <R> map(block: (R) -> Int) {}
}

fun calls(box: Box<Int>) {
    transform<Int> { value -> value }
    transform<String> { it.length }
    transform<String>({ value -> value.length })
    transform<String> here@{ value -> return@here value.length }
    1.extended<String> { value -> value.length }
    both<Int, String>({ first -> first + 1 }, { second -> second.length })
    box.map<String> { value -> value.length }
    Box<String> { value -> value.length }
    transform { value -> 1 } //~ K10006 nothing-gives-the-parameter-a-type
}
