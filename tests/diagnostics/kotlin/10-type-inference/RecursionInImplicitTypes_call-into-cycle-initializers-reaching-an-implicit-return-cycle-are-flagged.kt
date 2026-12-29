//! verdict: kotlinc 2.4.20 reject h=0eab8d5b6db182f3 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@9:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@11:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@13:18 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@15:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@17:21 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@19:27 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@21:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@23:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@23:42 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@26:18 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@28:10 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@30:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@34:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@38:42 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@41:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@44:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@46:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@46:18 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@49:25 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@52:27 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@54:29 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@58:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@60:31 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@67:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@72:28 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@74:27 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@80:20
//! tests: K10001 call-into-cycle
//! tests: K10001 initializer-into-cycle
//! tests: K10001 mutual-recursion
// A call outside a function body: a property's initializer or accessor, an
// `init` block, whose brace reports like any other block's, and the default
// value of a parameter, a local function's included. The brace of a `fun`
// expression reports nothing.
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun poisoned() = a()
              // ^^^ K10001 call-into-cycle
val top = a()
       // ^^^ K10001 initializer-into-cycle
val declared: Any = poisoned()
                 // ^^^^^^^^^^ K10001 initializer-into-cycle
val computed: Any get() = a()
                       // ^^^ K10001 initializer-into-cycle
fun parameter(p: Any = a(), q: Any = p) {}
                    // ^^^ K10001 initializer-into-cycle
class Primary(p: Any = a(), val q: Any = poisoned()) {
                    // ^^^ K10001 initializer-into-cycle
                                      // ^^^^^^^^^^ K10001 initializer-into-cycle
    val member = a()
              // ^^^ K10001 initializer-into-cycle
    init {
      // ^ K10001 initializer-into-cycle
        a()
     // ^^^ K10001 initializer-into-cycle
    }
    init {
        a()
     // ^^^ K10001 initializer-into-cycle
        println(1)
    }
    constructor(i: Int, j: Int, r: Any = a()) : this(i, r)
                                      // ^^^ K10001 initializer-into-cycle
    val block: Any
        get() { return a() }
                    // ^^^ K10001 initializer-into-cycle
    var both: Any
        get() = a()
             // ^^^ K10001 initializer-into-cycle
        set(v) { a() }
            // ^ K10001 initializer-into-cycle
              // ^^^ K10001 initializer-into-cycle
    fun method(p: Any = a()) {}
                     // ^^^ K10001 initializer-into-cycle
    companion object {
        val inCompanion = a()
                       // ^^^ K10001 initializer-into-cycle
        fun shared(p: Any = a()) {}
                         // ^^^ K10001 initializer-into-cycle
    }
    class Nested {
        val inNested = a()
                    // ^^^ K10001 initializer-into-cycle
        val read: Any get() = a()
                           // ^^^ K10001 initializer-into-cycle
    }
}
// A setter's parameter is in scope in the setter alone.
class Shadowed {
    var both: Any?
        get() = a()
             // ^^^ K10001 initializer-into-cycle
        set(a) { println(a) }
}
fun local() {
    fun defaults(p: Any? = a(), q: Any? = p) {}
                        // ^^^ K10001 initializer-into-cycle
    val literal = fun() { a() }
                       // ^^^ K10001 initializer-into-cycle
    defaults()
    println(literal)
}
object Single {
    val inObject = a()
                // ^^^ K10001 initializer-into-cycle
}
