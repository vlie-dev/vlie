//! language-version: 2.5
//! expect: none
//! tests: K01035 annotated-declaration
//! verdict: kotlinc 2.5.0 accept h=af093b2fe85cd08e
// A `(` before `val` or `var` opens the pattern, not an annotation's arguments.
@Target(AnnotationTarget.LOCAL_VARIABLE)
annotation class Mark(val value: Int = 0)

data class Two(val first: Int, val second: Int)

fun declarations(pair: Two) {
    @Mark (val first, val second) = pair
    println(first + second)
}

fun adjoining(pair: Two) {
    @Mark(val first, var second) = pair
    second += first
    println(second)
}

fun ownLine(pair: Two) {
    @Mark
    (val first, val second) = pair
    println(first + second)
}

fun withArguments(pair: Two) {
    @Mark (1) (val first, val second) = pair
    @[Mark] (val third = first, val fourth = second) = pair
    println(first + second + third + fourth)
}

fun loop(pairs: List<Two>) {
    for (@Mark (val first, val second) in pairs) println(first + second)
}
