//! verdict: kotlinc 2.5.0 reject h=39859512ac545c79 UPPER_BOUND_VIOLATED@6:21 UPPER_BOUND_VIOLATED@8:21 UPPER_BOUND_VIOLATED@10:24 UPPER_BOUND_VIOLATED@12:26
//! tests: K09006 function-type-argument
class Box<T : Number>
class Action<T : () -> Unit>

fun function(): Box<() -> Unit>? = null
                 // ^^^^^^^^^^ K09006
fun arity(): Action<(Int) -> Unit>? = null
                 // ^^^^^^^^^^^^^ K09006
fun nullable(): Action<(() -> Unit)?>? = null
                    // ^^^^^^^^^^^^^ K09006
fun suspending(): Action<suspend () -> Unit>? = null
                      // ^^^^^^^^^^^^^^^^^^ K09006

fun allowed(): Action<() -> Unit>? = null
