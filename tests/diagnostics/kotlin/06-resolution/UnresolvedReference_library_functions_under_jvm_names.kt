//! tests: K06004 library-functions-under-jvm-names
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=63ac56753fe47a8c
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

fun total(xs: List<Int>): Int = xs.sum() + xs.map { it * 2 }.sum()

fun mean(xs: List<Long>): Double = xs.average()

fun measured(xs: List<String>): Int = xs.sumOf { it.length }

fun later(a: Duration, b: Duration): Duration = a.plus(b)

fun delay(): Duration = 3.seconds
