//! from: testsWithStdLib/coroutines/inference/qualifiedResolvedExpressionInsideBuilderInference.kt
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=63f60240252c7fc3 RETURN_VALUE_NOT_USED@11:23 RETURN_VALUE_NOT_USED_COERCION@17:27
interface FlowCollector<in T> {
    suspend fun emit(value: T)
}

fun <T> flow(block: suspend FlowCollector<T>.() -> Unit): List<T> = TODO()

suspend fun outside() {
    kotlin.coroutines.coroutineContext
}

fun inside() {
    flow {
        emit(42)
        kotlin.coroutines.coroutineContext
    }
}
