//! verdict: kotlinc 2.4.20 accept h=15717c42b31257d9
//! tests: K09015 companion-extension-receiver-is-concrete-type
//! expect: none
class Box<T> {
    companion object {
        fun String.extFun() {}
    }
}
