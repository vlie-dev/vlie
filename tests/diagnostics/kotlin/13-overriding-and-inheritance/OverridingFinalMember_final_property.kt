//! tests: K13004 final-property
open class Holder {
    val fixed: Int = 0
}

class Sub : Holder() {
    override val fixed: Int = 1
              // ^^^^^ K13004
}
