open class Base {
    open fun present() {}
}

class Derived : Base() {
    override fun present() {}
    override fun absent() {}
              // ^^^^^^ K13003
}
