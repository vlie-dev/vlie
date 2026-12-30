//! expect: none
//! verdict: kotlinc 2.4.20 accept h=147f36424dd29e6c
//! tests: K06004 cast-of-stable-member
// A cast `p as T` that completes proves a stable member property a `T` for
// the code after it, as it does a local.
open class Base
class Sub : Base() {
    fun only() {}
}

class C(val value: Base) {
    fun f() {
        value as Sub
        value.only()
    }

    fun g() {
        this.value as Sub
        this.value.only()
    }
}
