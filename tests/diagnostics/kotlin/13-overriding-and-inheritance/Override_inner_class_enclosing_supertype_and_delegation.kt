//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a5ceef69e4a8e851
open class Outer<T> {
    abstract inner class Base {
        abstract fun f(t: T)
    }
}

class Sub<U> : Outer<U>() {
    inner class D : Base() {
        override fun f(t: U) {}
    }
}

interface Log {
    fun log(m: String)
    fun log(m: () -> String)
}

interface Shape {
    fun area(): Int
}

class Delegated(l: Log) : Log by l, Shape {
    override fun area(): Int = 1
}
