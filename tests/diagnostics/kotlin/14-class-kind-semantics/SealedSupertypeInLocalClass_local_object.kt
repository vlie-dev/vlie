sealed interface Shape

fun f() {
    object Circle : Shape
                 // ^^^^^ K14029 local-object
}
