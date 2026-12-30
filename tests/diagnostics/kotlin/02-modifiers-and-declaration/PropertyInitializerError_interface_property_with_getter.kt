//! verdict: kotlinc 2.4.20 accept h=f3842ad481064fb8
//! tests: K02027 interface-property-with-getter
//! expect: none
interface Contract {
    val x: Int get() = 1
    val y: Int
}
