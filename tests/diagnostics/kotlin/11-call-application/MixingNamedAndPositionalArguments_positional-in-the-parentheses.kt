//! tests: K11007 positional-in-the-parentheses
//! verdict: kotlinc 2.4.20 reject h=44a847ae97e8d96e NO_VALUE_FOR_PARAMETER@22:5 MIXING_NAMED_AND_POSITIONAL_ARGUMENTS@22:23
@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Marked

fun <T> transform(block: (T) -> Int) {}
fun named(first: Int, second: Int = 1, block: () -> Unit) {}
fun many(vararg values: Int, block: () -> Unit) {}

fun annotatedAndLabeled() {
    transform<Int> @Marked { x -> x }
    transform<Int> here@{ x -> return@here x }
    transform<Int> @Marked here@{ x -> x }
    transform<Int>() @Marked { x -> x }
}

fun afterNamedArguments() {
    named(first = 1) {}
    named(second = 2, first = 1) {}
    named(first = 1, 2) {}
    named(second = 1, 2) {} //~ K11007 positional-in-the-parentheses
}

fun afterVararg() {
    many {}
    many() {}
    many(1, 2) {}
}
