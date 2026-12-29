//! verdict: kotlinc 2.4.20 accept h=eea9beb7cfa5e470
//! expect: none
// ===== file: Sam.java =====
public interface Sam<P, R> {
    R apply(P value);
}
// ===== file: TransformerDsl.kt =====
class TransformerDsl {
    inline fun <reified P : Any> transform(crossinline callback: (P) -> Any): String = ""
    fun <P : Any, R : Any> transform(callback: Sam<P, R>): Int = 0
    fun <A : Any> dispatch(fn: (A) -> Any): Int = 0
    fun <A : Any, B : Any> dispatch(fn: (A, B) -> Any): String = ""
}
// ===== file: Use.kt =====
class FnImpl : (String) -> String {
    override fun invoke(value: String): String = value
}

fun probeExplicit(dsl: TransformerDsl, sam: Sam<String, String>): Int = dsl.transform(sam)

fun probeImplicit(dsl: TransformerDsl, sam: Sam<String, String>): Int = with(dsl) {
    transform(sam)
}

fun probeFunctionSubclass(dsl: TransformerDsl, fn: FnImpl): String = dsl.transform(fn)

fun probeArityDistinct(dsl: TransformerDsl, fn: (String) -> String): Int = dsl.dispatch(fn)
