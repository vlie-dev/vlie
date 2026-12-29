//! verdict: kotlinc 2.4.20 reject h=a3eeae320b655f7d INCOMPATIBLE_MODIFIERS@2:20 INCOMPATIBLE_MODIFIERS@2:23 INCOMPATIBLE_MODIFIERS@6:28 INCOMPATIBLE_MODIFIERS@6:31 INCOMPATIBLE_MODIFIERS@10:5 INCOMPATIBLE_MODIFIERS@10:12 INCOMPATIBLE_MODIFIERS@13:5 INCOMPATIBLE_MODIFIERS@13:13 INCOMPATIBLE_MODIFIERS@16:5 INCOMPATIBLE_MODIFIERS@16:13 INCOMPATIBLE_MODIFIERS@19:5 INCOMPATIBLE_MODIFIERS@19:11 INCOMPATIBLE_MODIFIERS@22:5 INCOMPATIBLE_MODIFIERS@22:10 INCOMPATIBLE_MODIFIERS@25:5 INCOMPATIBLE_MODIFIERS@25:10 INCOMPATIBLE_MODIFIERS@28:5 INCOMPATIBLE_MODIFIERS@28:10 INCOMPATIBLE_MODIFIERS@31:5 INCOMPATIBLE_MODIFIERS@31:10 INCOMPATIBLE_MODIFIERS@34:5 INCOMPATIBLE_MODIFIERS@34:10 INCOMPATIBLE_MODIFIERS@37:5 INCOMPATIBLE_MODIFIERS@37:12 INCOMPATIBLE_MODIFIERS@40:5 INCOMPATIBLE_MODIFIERS@40:10 VALUE_CLASS_WITHOUT_JVM_INLINE_ANNOTATION@40:10 INCOMPATIBLE_MODIFIERS@43:5 INCOMPATIBLE_MODIFIERS@43:12 INCOMPATIBLE_MODIFIERS@48:5 INCOMPATIBLE_MODIFIERS@48:11 CONST_VAL_WITHOUT_INITIALIZER@51:5 INCOMPATIBLE_MODIFIERS@51:5 ABSTRACT_PROPERTY_IN_NON_ABSTRACT_CLASS@51:11 INCOMPATIBLE_MODIFIERS@51:11 INCOMPATIBLE_MODIFIERS@55:5 INCOMPATIBLE_MODIFIERS@55:11 NOTHING_TO_OVERRIDE@55:11 CANNOT_WEAKEN_ACCESS_PRIVILEGE@61:5 INCOMPATIBLE_MODIFIERS@61:5 INCOMPATIBLE_MODIFIERS@61:13 INCOMPATIBLE_MODIFIERS@65:16 INCOMPATIBLE_MODIFIERS@65:28 INCOMPATIBLE_MODIFIERS@69:5 INCOMPATIBLE_MODIFIERS@69:12
interface Variance<in out T>
//                 ^^ K02010 variance
//                    ^^^ K02010 variance
interface Envelope<T>
fun projection(v: Envelope<in out Int>) = v
//                         ^^ K02010 variance
//                            ^^^ K02010 variance
abstract class Base {
    public private fun visibility() {}
//  ^^^^^^ K02010 visibility-pair
//         ^^^^^^^ K02010 visibility-pair
    private abstract fun hidden()
//  ^^^^^^^ K02010 private-outside-class
//          ^^^^^^^^ K02010 private-outside-class
    private open val state = 1
//  ^^^^^^^ K02010 private-outside-class
//          ^^^^ K02010 private-outside-class
    final open fun modality() {}
//  ^^^^^ K02010 modality-pair
//        ^^^^ K02010 modality-pair
    open sealed class Sealed
//  ^^^^ K02010 modality-pair
//       ^^^^^^ K02010 modality-pair
    data open class Opened(val x: Int)
//  ^^^^ K02010 data-pair
//       ^^^^ K02010 data-pair
    data abstract class Abstracted(val x: Int)
//  ^^^^ K02010 data-pair
//       ^^^^^^^^ K02010 data-pair
    data sealed class Closed(val x: Int)
//  ^^^^ K02010 data-pair
//       ^^^^^^ K02010 data-pair
    data inner class Nested(val x: Int)
//  ^^^^ K02010 data-pair
//       ^^^^^ K02010 data-pair
    inline data class Inlined(val x: String)
//  ^^^^^^ K02010 data-pair
//         ^^^^ K02010 data-pair
    data value class Valued(val x: Int)
//  ^^^^ K02010 data-pair
//       ^^^^^ K02010 data-pair
    sealed inner class Held
//  ^^^^^^ K02010 sealed-inner
//         ^^^^^ K02010 sealed-inner
}
object Constants {
    const open val opened = 1
//  ^^^^^ K02010 const-pair
//        ^^^^ K02010 const-pair
    const abstract val abstracted: Int //~ K02013
//  ^ K02019
//  ^^^^^ K02010 const-pair
//        ^^^^^^^^ K02010 const-pair
    const override val overridden = 1 //~ K13003
//  ^^^^^ K02010 const-pair
//        ^^^^^^^^ K02010 const-pair
}
open class Parent { open fun f() {} }
class Child : Parent() {
    private override fun f() {}
//  ^^^^^^^ K02010 private-override
//          ^^^^^^^^ K02010 private-override
}
inline fun run(crossinline noinline block: () -> Unit) {}
//             ^^^^^^^^^^^ K02010 crossinline-noinline
//                         ^^^^^^^^ K02010 crossinline-noinline
@JvmInline
    inline value class Wrapped(val x: Int)
//  ^^^^^^ K02010 inline-value
//         ^^^^^ K02010 inline-value
