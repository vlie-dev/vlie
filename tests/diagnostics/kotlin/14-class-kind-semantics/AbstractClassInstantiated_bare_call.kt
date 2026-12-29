fun make() {
    val x = Shape()
         // ^^^^^^^ K14031 bare-call
}

abstract class Shape
