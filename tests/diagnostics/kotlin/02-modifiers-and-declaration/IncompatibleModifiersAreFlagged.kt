interface Variance<in out T>
//                 ^^ K02010 in-with-out-on-type-parameter
//                    ^^^ K02010 out-with-in-on-type-parameter
fun projection(v: Envelope<in out Int>) = v
//                         ^^ K02010 in-with-out-on-projection
//                            ^^^ K02010 out-with-in-on-projection

inline data class Inlined(val x: String) //~ K02010 inline-with-data
//~^ K02010 data-with-inline

abstract class Base {
    private abstract fun hidden()
//  ^^^^^^^ K02010 private-on-abstract-function
//          ^^^^^^^^ K02010 abstract-private-function
    private open val state = 1
//  ^^^^^^^ K02010 private-on-open-property
//          ^^^^ K02010 open-private-property
    private abstract class Nested
    private open class Opened
    abstract open fun redundant()
}

open sealed class Sealed //~ K02010 open-with-sealed
//~^ K02010 sealed-with-open
sealed abstract class Redundant
data object Single
interface Envelope<T>
