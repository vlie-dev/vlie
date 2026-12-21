open class Base {
    fun sealed() {}
}

class Derived : Base() {
    override fun sealed() {}
              // ^^^^^^ K13004
}
