//! tests: K09015 shadowed-outer-type-parameter
//! expect: none
class Box<T> {
    companion object {
        fun <T> T.extFun(): T = this
        val <T> T.extProp: T get() = this
    }
}

class CompBox<T> {
    companion object {
        class T
        fun T.ext() {}
    }
}

class AliasBox<T> {
    companion object {
        typealias T = String
        fun T.ext() {}
    }
}

class NamedCompBox<T> {
    companion object Named {
        class T
        fun T.ext() {}
    }
}
