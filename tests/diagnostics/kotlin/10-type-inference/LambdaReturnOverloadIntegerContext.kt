//! tests: K10004 lambda-return-overload-integer-context
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=f65d38a84368bfe8
class Stream<out T>

@OverloadResolutionByLambdaReturnType
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
fun <T> Stream<T>.select(delay: (T) -> Long): Stream<T> = this

@JvmName("selectDuration")
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun <T> Stream<T>.select(label: (T) -> String): Stream<T> = this

fun directResult(x: Stream<Int>): Stream<Int> = x.select { value -> 0 }

fun takeIntStream(x: Stream<Int>) {}
fun takeAnyStream(x: Stream<Any>) {}

fun nestedResult(x: Stream<Int>) {
    takeIntStream(x.select { value -> 1 })
    takeAnyStream(x.select { value -> 2 })
}
