//! tests: K16012 import-alias
import kotlin.concurrent.Volatile as Shared

object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

class Holder {
    @delegate:Shared var value: Int by Cell //~ K16012
}
