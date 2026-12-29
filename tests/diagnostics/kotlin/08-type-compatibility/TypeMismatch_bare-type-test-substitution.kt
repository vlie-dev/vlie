//! tests: K08001 bare-type-test-substitution
//! verdict: kotlinc 2.4.20 reject h=96c21948d0770b9e INITIALIZER_TYPE_MISMATCH@15:24 INITIALIZER_TYPE_MISMATCH@19:31 INITIALIZER_TYPE_MISMATCH@22:19
// A generic class a test or cast names without type arguments takes them from
// the type of the tested value.
interface Either<out A, out B>
interface Left<out A> : Either<A, Nothing> {
    val value: A
}
interface Right<out B> : Either<Nothing, B> {
    val value: B
}

fun test(e: Either<String, Int>) {
    if (e is Left) {
        val wrong: Int = e.value //~ K08001
    }
    when (e) {
        is Right -> {
            val wrong: String = e.value //~ K08001
        }
    }
    val cast: Int = (e as Left).value //~ K08001
}

fun <T> add(to: Collection<T>, all: Collection<T>) {
    if (to is LinkedHashSet) {
        to.addAll(all)
    }
}
