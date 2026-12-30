//! verdict: kotlinc 2.5.0 accept h=a247b8b253303e86
//! tests: K09004 variance-on-local-class
//! expect: none
fun host() {
    class Local<out T>(val value: T)
}
