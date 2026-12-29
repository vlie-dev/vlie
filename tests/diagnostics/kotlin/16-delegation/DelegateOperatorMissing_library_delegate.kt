//! tests: K16006 library-extension
//! tests: K16007 library-extension
//! tests: K16006 library-delegate
//! tests: K16007 library-delegate
// A library's operators are told from its property accessors: `Lazy.value`
// has a getter named `getValue` in its class file, and the operator is the
// extension beside it.
import kotlin.properties.Delegates
import kotlin.properties.ReadOnlyProperty
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty
class Unrelated
fun <T> readOnly(): ReadOnlyProperty<Any?, T> = throw Exception()
fun <T> readWrite(): ReadWriteProperty<Any?, T> = throw Exception()
fun locals(values: Map<String, Int>) {
    val a: Int by lazy { 1 }
    val b by lazy { 1 }
    val c: String by readOnly<String>()
    var d: String by readWrite<String>()
    var e: Int by Delegates.observable(1) { _, _, _ -> }
    val f: Int by values
    var g by readOnly<String>()
          // ^^^^^^^^^^^^^^^^^^ K16006
    val h by Unrelated()
          // ^^^^^^^^^^^ K16006
}
class Members(values: Map<String, Int>) {
    val a: Int by lazy { 1 }
    var b: Int by Delegates.notNull()
    var c: Int by lazy { 1 }
               // ^^^^^^^^^^ K16007
    val d by Unrelated()
          // ^^^^^^^^^^^ K16007
}
// An override hides the library member it overrides.
class Overriding : ReadWriteProperty<Any?, String> {
    override fun getValue(thisRef: Any?, property: KProperty<*>): String = ""
    override fun setValue(thisRef: Any?, property: KProperty<*>, value: String) {}
}
class Overridden {
    var a: String by Overriding()
}
fun overridden() {
    var a: String by Overriding()
    val b by Overriding()
    val c: String = b
}
