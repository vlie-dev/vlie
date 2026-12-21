sealed class Shape

fun f() {
    class Circle : Shape()
                // ^^^^^ K14029
}
