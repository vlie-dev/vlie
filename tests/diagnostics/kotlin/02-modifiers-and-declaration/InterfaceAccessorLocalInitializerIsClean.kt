//! tests: K02027 interface-local-initializer
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1d2600595406206f
interface I {
    val value: Int
        get() {
            val local = 1
            return local
        }
    val function: () -> Int
        get() = {
            val local = 2
            local
        }
    val obj: Any
        get() = object { val member = 3 }
}
