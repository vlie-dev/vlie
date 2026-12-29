//! tests: K16015 mismatched-result
//! tests: K16015 nullable-result
//! tests: K16015 generic-delegate
//! tests: K16017 generic-delegate
// `getValue` has to return the declared type of the local it backs, with the
// delegate's type arguments in place of its class's type variables.
import kotlin.reflect.KProperty
class Text {
    operator fun getValue(thisRef: Any?, desc: KProperty<*>): String = ""
}
class MaybeText {
    operator fun getValue(thisRef: Any?, desc: KProperty<*>): String? = ""
}
class Holder<T> {
    operator fun getValue(thisRef: Any?, desc: KProperty<*>): T = throw Exception()
}
fun <A> holder() = Holder<A>()
fun locals() {
    val number: Int by Text()
                    // ^^^^^^ K16015
    val text: String by MaybeText()
                     // ^^^^^^^^^^^ K16015
    val lazily: Int by lazy { 1 }
    val matching: String by Text()
    val nullable: String? by Text()
    val inferred: String by Holder()
    val inferredByCall: String by holder()
    val written: String by Holder<String>()
    val derived by Text()
    val use: String = derived
}
class Members {
    val inferred: String by Holder()
    val lazily: Int by lazy { 1 }
}
