//! expect: none
// ===== file: tool.main.kts =====
@file:Suppress("unused")

import kotlin.math.max

val limit = max(3, 4)
var total = 0

for (step in 0 until limit) {
    total += step
}

if (total > 3) {
    println("large")
} else {
    println("small")
}

while (total > 0) total--

fun describe(value: Int): String = "value $value"

println(describe(total)); println("done")

listOf(1, 2, 3).forEach { item ->
    println(item)
}

val doubled: Int
    get() = limit * 2

val (first, second) = 1 to 2
total = first + second
