package org.vlie.corpus

import kotlin.math.PI
import kotlin.properties.Delegates

/**
 * Shapes exercises the Kotlin syntax a grammar meets every day: sealed
 * hierarchies, data and value classes, `when`, lambdas, extension functions,
 * string templates and raw strings.
 */
sealed interface Shape {
    val area: Double
}

data class Circle(val radius: Double) : Shape {
    init {
        require(radius >= 0) { "radius < 0: $radius" }
    }

    override val area: Double
        get() = PI * radius * radius
}

data class Square(val side: Double) : Shape {
    override val area get() = side * side
}

@JvmInline
value class Meters(val value: Double)

object Registry {
    private val shapes = mutableListOf<Shape>()
    var limit: Int by Delegates.observable(10) { _, old, new -> println("$old -> $new") }

    fun add(vararg shape: Shape) = shapes.addAll(shape)

    fun total(): Double = shapes.sumOf { it.area }
}

fun describe(shape: Shape): String = when (shape) {
    is Circle -> if (shape.radius == 0.0) "a point" else "a circle of radius ${shape.radius}"
    is Square -> "a square of side ${shape.side}"
}

fun <T : Shape> List<T>.largest(): T? = maxByOrNull(Shape::area)

inline fun <reified T> List<Any?>.only(): List<T> = filterIsInstance<T>()

fun report(): String {
    val raw = """
        |Shapes:
        |  circle "round" ${'$'}literal
        |  total ${Registry.total()}
    """.trimMargin()
    val char = '\''
    val big = 1_000_000L
    val hex = 0xFF_FF
    val ratio = 1.5e-3f
    val `weird name` = listOf(1, 2, 3).map { it * 2 }.filter { n -> n > 2 }
    return raw + char + big + hex + ratio + `weird name`
}
