fun make() {
    val x = Shape()
         // ^^^^^^^ K14032 bare-call
}

sealed class Shape
