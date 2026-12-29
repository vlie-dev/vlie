//! expect: none
class Box<T> {
    companion object {
        fun <T> helper() {
            fun T.localExt(): T = this
        }
    }
}
