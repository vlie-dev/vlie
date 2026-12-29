//! verdict: kotlinc 2.4.20 accept h=d7ed3826f89d53f6
//! tests: K09015 non-companion-object-extension-receiver
//! expect: none
class Box<T> {
    object Nested {
        fun String.extFun() {}
    }
}
