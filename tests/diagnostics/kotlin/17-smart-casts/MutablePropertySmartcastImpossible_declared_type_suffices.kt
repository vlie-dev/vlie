//! expect: none
//! tests: K17001 declared-type-suffices
// An unstable property that a type test guards is no error while every read
// of it needs only its declared type.
open class Base {
    fun shared() {}
}

class Sub : Base()

class C(var value: Base) {
    fun f() {
        if (value is Sub) value.shared()
    }
}
