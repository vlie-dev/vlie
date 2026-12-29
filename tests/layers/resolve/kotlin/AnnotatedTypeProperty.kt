import kotlin.RequiresOptIn

fun main() {
    val x: @RequiresOptIn String = "ok"
    val y: @Suppress("FOO") Int = 1
}
