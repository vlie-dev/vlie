//! expect: none
//! verdict: kotlinc 2.4.20 accept h=537dc162e21e828b
//! tests: K16015 class-type-parameter
import kotlin.reflect.KProperty

// `getValue` returns the delegate class's own `T`, so the written type of
// the property says what it is.
class Cell<T>(private var value: T) {
    operator fun getValue(thisRef: Nothing?, property: KProperty<*>): T = value

    operator fun setValue(thisRef: Nothing?, property: KProperty<*>, value: T) {
        this.value = value
    }
}

fun use() {
    var flag: Boolean by Cell(true)
    var text: String by Cell("")
    flag = false
    text = "changed"
}
