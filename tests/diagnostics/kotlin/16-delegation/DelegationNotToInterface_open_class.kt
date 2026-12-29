//! tests: K16001 open-class
interface Named {
    fun name(): String
}

open class Base

class Wrapper(b: Base) : Base by b
                      // ^^^^ K16001
