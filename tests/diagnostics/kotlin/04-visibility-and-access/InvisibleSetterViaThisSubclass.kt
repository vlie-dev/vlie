open class Base {
    var value: Int = 0
        private set
}

class Sub : Base() {
    fun update() {
        this.value = 3
          // ^^^^^ K04003
    }
}
