//! verdict: kotlinc 2.4.20 reject h=7fb704ef7c5cc2ee ARGUMENT_TYPE_MISMATCH@12:9 CANNOT_INFER_PARAMETER_TYPE@12:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@12:11
// Near-miss for #3122: calling `Raise<String>.bind()` on an `Either<Int, A>`
// with a mismatched error type still fails resolution.
sealed class Either<out A, out B>
interface Raise<in Error> {
    fun <A> Either<Error, A>.bind(): A
}
inline fun <Error, A> either(block: Raise<Error>.() -> A): Either<Error, A> = TODO()

fun wrongErrorType(e: Either<Int, String>): Either<String, String> =
    either {
        e.bind() //~ K06011
    }
