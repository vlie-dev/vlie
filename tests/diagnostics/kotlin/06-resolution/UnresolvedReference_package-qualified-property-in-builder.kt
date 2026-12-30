//! verdict: kotlinc 2.5.0 reject h=e43d059e413f318c UNRESOLVED_REFERENCE@9:23 UNRESOLVED_REFERENCE@16:27
interface FlowCollector<in T> {
    suspend fun emit(value: T)
}

fun <T> flow(block: suspend FlowCollector<T>.() -> Unit): List<T> = TODO()

suspend fun outside() {
    kotlin.coroutines.missingContext
//                    ^ K06004 absent-package-member
}

fun inside() {
    flow {
        emit(42)
        kotlin.coroutines.missingContext
//                        ^ K06004 absent-package-member
    }
}
