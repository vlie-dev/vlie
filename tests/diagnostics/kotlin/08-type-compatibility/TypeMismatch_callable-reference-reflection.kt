//! tests: K08001 callable-reference-reflection
//! verdict: kotlinc 2.5.0 reject h=a3c7ae20e7a37e47 INITIALIZER_TYPE_MISMATCH@12:58 INITIALIZER_TYPE_MISMATCH@14:59 INITIALIZER_TYPE_MISMATCH@16:48 INITIALIZER_TYPE_MISMATCH@18:40 INITIALIZER_TYPE_MISMATCH@20:39
import kotlin.reflect.KFunction
import kotlin.reflect.KMutableProperty
import kotlin.reflect.KMutableProperty1
import kotlin.reflect.KProperty

class Box(val readOnly: Int, var mutable: Int)
fun nonTrail(vararg xs: Int, suffix: String) {}

fun test() {
    val mutInvariant: KMutableProperty1<Box, Any> = Box::mutable
    //~^ K08001
    val readOnlyAsMut: KMutableProperty1<Box, Int> = Box::readOnly
    //~^ K08001
    val baseMutBad: KMutableProperty<*> = Box::readOnly
    //~^ K08001
    val baseFnBad: KFunction<*> = Box::readOnly
    //~^ K08001
    val basePropBad: KProperty<*> = ::nonTrail
    //~^ K08001
}
