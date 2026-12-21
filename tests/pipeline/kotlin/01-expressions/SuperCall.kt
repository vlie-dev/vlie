open class Animal {
    open fun speak(): String = "..."
}

class Dog : Animal() {
    override fun speak(): String = "Woof! " + super.speak()
}
