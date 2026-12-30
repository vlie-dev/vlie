//! verdict: kotlinc 2.5.0 accept h=471257cd9f712e0d
//! tests: K02018 getter-empty-params
//! expect: none
class Holder {
    val x: Int
        get() = 1
}
