//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0f950cc038886ac2
// An anonymous function takes every receiver type a named one takes.
@Target(AnnotationTarget.TYPE)
annotation class Mark

val qualified = fun kotlin.String.(): Int = length
val parenthesized = fun (Int).(other: Int): Int = this + other
val nullable = fun String?.(): Int = this?.length ?: 0
val generic = fun kotlin.collections.List<Int>.(): Int = size
val ofFunction = fun ((Int) -> Int).(): Int = this(1)
val annotated = fun @Mark String.(): Int = length
val afterLineBreak = fun Int
    .(): Int = this
