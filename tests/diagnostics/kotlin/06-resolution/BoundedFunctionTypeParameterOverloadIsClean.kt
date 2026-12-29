//! verdict: kotlinc 2.4.20 accept h=193a91faf3d82d65
//! expect: none
// ===== file: Sam.java =====
public interface Sam<P, R> {
    R apply(P value);
}
// ===== file: BoundedDsl.kt =====
interface Marker

open class FnImpl : (String) -> String {
    override fun invoke(value: String): String = value
}

class BoundedDsl {
    fun <A : Any> take(callback: (A) -> Any): A = throw UnsupportedOperationException()
    fun <P : Any, R : Any> take(callback: Sam<P, R>): Int = 0
    fun <A : Any> sus(callback: suspend (A) -> Any): A = throw UnsupportedOperationException()
}
// ===== file: Use.kt =====
fun <F : FnImpl> probeBoundedFunction(dsl: BoundedDsl, fn: F): String =
    dsl.take(fn)

fun <F : FnImpl> probeBoundedFunctionImplicit(dsl: BoundedDsl, fn: F): String =
    with(dsl) { take(fn) }

fun <F : (String) -> String> probeDirectFunctionBound(dsl: BoundedDsl, fn: F): String =
    dsl.take(fn)

fun <F : (String) -> String, G : F> probeChainedFunctionBound(dsl: BoundedDsl, fn: G): String =
    dsl.take(fn)

fun <F> probeMultiBound(dsl: BoundedDsl, fn: F): String where F : Marker, F : (String) -> String =
    dsl.take(fn)

fun probeSuspendClass(dsl: BoundedDsl, fn: FnImpl): String =
    dsl.sus(fn)

fun <F : FnImpl> probeSuspendBounded(dsl: BoundedDsl, fn: F): String =
    dsl.sus(fn)

fun <F : (String) -> String> probeSuspendDirectBound(dsl: BoundedDsl, fn: F): String =
    dsl.sus(fn)

fun <F : Sam<String, String>> probeBoundedSam(dsl: BoundedDsl, sam: F): Int =
    dsl.take(sam)

fun <F : Sam<String, String>> probeBoundedSamImplicit(dsl: BoundedDsl, sam: F): Int =
    with(dsl) { take(sam) }
