abstract class Shape(val n: Int)

enum class Kind : Shape(0) {
               // ^^^^^ K14018 abstract-class
    A
}
