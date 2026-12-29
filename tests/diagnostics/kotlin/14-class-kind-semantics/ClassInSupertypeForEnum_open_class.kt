open class Base

enum class E : Base() {
            // ^^^^ K14018 open-class
    A
}
