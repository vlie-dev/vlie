//! expect: none
//! tests: K09015 local-extension-in-companion-method
class Box<T> {
    companion object {
        fun <T> helper() {
            fun T.localExt(): T = this
        }
    }
}
