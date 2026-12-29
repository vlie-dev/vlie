//! tests: K16004 other-target
//! expect: none
annotation class Tag

class Holder {
    @property:Tag val first: Int = 1
    @field:Tag val second: Int = 2
    @Tag val third: Int = 3
}
