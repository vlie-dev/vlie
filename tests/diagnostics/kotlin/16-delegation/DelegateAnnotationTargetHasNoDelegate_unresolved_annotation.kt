//! tests: K16004 unresolved-annotation
//! tests: K16012 unresolved-annotation
//! expect: none
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

class Holder {
    @delegate:Missing val plain: Int = 1
    @delegate:Missing var delegated: Int by Cell
}

annotation class Tag

@delegate:Tag val <Tag> Tag.property: Int get() = 0
