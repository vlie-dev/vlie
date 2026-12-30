//! verdict: kotlinc 2.4.20 accept h=c9c9fc432d99c68c
//! expect: none
//! tests: K09015 local-extension-in-companion-method
class Box<T> {
    companion object {
        fun <T> helper() {
            fun T.localExt(): T = this
        }
    }
}
