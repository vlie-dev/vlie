package org.vlie.corpus

/**
 * Modern exercises syntax that became stable from Kotlin 1.9 to 2.4: data
 * objects, `entries`, `..<`, definitely non-nullable types, guard conditions
 * in `when`, multi-dollar interpolation, non-local `break` and `continue`,
 * context parameters and nested type aliases.
 */
sealed interface Event {
    data object Started : Event
    data class Moved(val x: Int, val y: Int) : Event
    data class Failed(val reason: String, val retryable: Boolean) : Event
}

enum class Level { LOW, HIGH }

class Logger(val name: String) {
    fun log(message: String) = println("[$name] $message")
}

class Grid {
    typealias Cell = Pair<Int, Int>

    fun cells(size: Int): List<Cell> = (0..<size).flatMap { x -> (0..<size).map { y -> x to y } }
}

context(logger: Logger)
fun describe(event: Event): String = when (event) {
    Event.Started -> "started"
    is Event.Moved if event.x == 0 && event.y == 0 -> "stayed"
    is Event.Moved -> "moved to ${event.x}, ${event.y}"
    is Event.Failed if event.retryable -> "failed, retrying".also { logger.log(event.reason) }
    is Event.Failed -> "failed: ${event.reason}"
}

fun <T> firstNonNull(values: List<T>): T & Any = values.firstNotNullOf { it }

fun schema(field: String): String = $$"""
    {
      "$schema": "https://json-schema.org/draft/2020-12/schema",
      "title": "$$field",
      "cost": "$9.99"
    }
""".trimIndent()

fun sumUntilNegative(values: List<Int>): Int {
    var total = 0
    for (value in values) {
        value.let {
            if (it < 0) break
            if (it == 0) continue
            total += it
        }
    }
    return total
}

fun main() {
    with(Logger("corpus")) {
        log(describe(Event.Moved(0, 0)))
        log(describe(Event.Failed("timeout", retryable = true)))
    }
    val levels = Level.entries.map { it.name.lowercase() }
    val (_, second) = Grid().cells(2).first()
    val pairs = mapOf(1 to "one").map { (_, v) -> v }
    println(levels + second + pairs + firstNonNull(listOf(null, 3)) + schema("name") + sumUntilNegative(listOf(1, 0, -1)))
}
