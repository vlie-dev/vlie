open class Base {
    open val id: Int = 0
}

class Derived : Base() {
    fun f() {
        val x = super@Derived?.id
             // ^^^^^^^^^^^^^ K12003
    }
}
