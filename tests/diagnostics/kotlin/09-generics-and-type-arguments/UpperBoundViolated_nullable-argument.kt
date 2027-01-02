//! verdict: kotlinc 2.5.0 reject h=a4ae7a1f7cb0d906 UPPER_BOUND_VIOLATED@7:21 UPPER_BOUND_VIOLATED@9:18 UPPER_BOUND_VIOLATED@11:22
//! tests: K09006 nullable-argument
class Box<T : Number>
class NullableBox<T : Number?>
typealias NullableInt = Int?

fun nullable(): Box<Int?>? = null
                 // ^^^^ K09006
fun alias(): Box<NullableInt>? = null
              // ^^^^^^^^^^^ K09006
fun projected(): Box<out Int?>? = null
                  // ^^^^^^^^ K09006

fun allowed(): NullableBox<Int?>? = null
fun nullableBox(): Box<Int>? = null
