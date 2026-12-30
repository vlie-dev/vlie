//! tests: K11003 inherited-function-value-to-suspend-sam
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a4cc5d2ef7c4509b
interface Source<out T> {
    suspend fun collect(collector: SuspendCollector<T>)
}

fun interface SuspendCollector<in T> {
    suspend fun accept(value: T)
}

fun interface FunctionValue<in T> : (T) -> Unit {
    override fun invoke(value: T)
}

suspend fun <T> Source<T>.consume(plain: (T) -> Unit, inherited: FunctionValue<T>) {
    collect(plain)
    collect(inherited)
}
