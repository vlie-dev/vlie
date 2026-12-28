//! verdict: kotlinc 2.4.20 reject h=477ea3e720aec7a3 INITIALIZER_TYPE_MISMATCH@11:51 INITIALIZER_TYPE_MISMATCH@13:52 INITIALIZER_TYPE_MISMATCH@15:41 INITIALIZER_TYPE_MISMATCH@17:33 INITIALIZER_TYPE_MISMATCH@19:35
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
