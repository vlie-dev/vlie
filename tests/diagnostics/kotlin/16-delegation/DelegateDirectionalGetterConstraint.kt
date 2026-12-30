//! tests: K16015 directional-getter-constraint
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=385cdcfbb5d19fe6
import kotlin.reflect.KProperty

open class Base
class Derived : Base()
class Box<T>(val value: T)
class Getter<T>(private val value: T) {
    operator fun getValue(ref: Any?, property: KProperty<*>): T = value
}
class Provider<T>(private val value: T) {
    operator fun provideDelegate(ref: Any?, property: KProperty<*>): Getter<T> = Getter(value)
}
class BoxGetter<T>(private val value: T) {
    operator fun getValue(ref: Any?, property: KProperty<*>): Box<T> = Box(value)
}
fun delegates() {
    val direct: Base by Getter(Derived())
    val provided: Base by Provider(Derived())
    val invariant: Box<Base> by BoxGetter(Derived())
}
