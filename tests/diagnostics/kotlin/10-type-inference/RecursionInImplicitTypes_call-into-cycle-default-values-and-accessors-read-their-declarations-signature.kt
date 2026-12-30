//! verdict: kotlinc 2.4.20 reject h=0f70f11c939a6bb4 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@9:31 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@11:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@16:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@18:24 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@20:32 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@22:30 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@24:40 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@28:30 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@30:31 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@30:52 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@33:41 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@35:28 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@39:20 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@39:42 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@42:25 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@45:35 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@45:70 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@50:22
//! tests: K10001 call-into-cycle
//! tests: K10001 initializer-into-cycle
//! tests: K10001 mutual-recursion
// A default value or an accessor sees the parameters, the receiver and the
// type parameters of the declaration that writes it, so a call or an operator
// on one of them resolves as in a function body.
class V {
    operator fun plus(o: V) = a()
                           // ^^^ K10001 call-into-cycle
    fun mem() = a()
             // ^^^ K10001 call-into-cycle
}
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun one(v: V, p: Any = v + v) {}
                    // ^^^^^ K10001 initializer-into-cycle
fun <T : V> two(v: T, p: Any = v.mem()) {}
                            // ^^^^^^^ K10001 initializer-into-cycle
class Primary(v: V, p: Any = v + v) {
                          // ^^^^^ K10001 initializer-into-cycle
    constructor(v: V, i: Int, p: Any = v.mem()) : this(v, p)
                                    // ^^^^^^^ K10001 initializer-into-cycle
    var x: V
        get() = V()
        set(value) { println(value.mem()) }
                          // ^^^^^^^^^^^ K10001 initializer-into-cycle
    fun method(v: V, p: Any = this.x + v, q: Any = x.mem()) {}
                           // ^^^^^^^^^^ K10001 initializer-into-cycle
                                                // ^^^^^^^ K10001 initializer-into-cycle
    class Nested(val v: V, val w: Any = v.mem()) {
                                     // ^^^^^^^ K10001 initializer-into-cycle
        val z: Any get() = v + v
                        // ^^^^^ K10001 initializer-into-cycle
    }
}
fun V.ext(p: Any = this + this, q: Any = mem()) {}
                // ^^^^^^^^^^^ K10001 initializer-into-cycle
                                      // ^^^^^ K10001 initializer-into-cycle
val V.prop: Any get() = this + mem2()
                     // ^^^^^^^^^^^^^ K10001 initializer-into-cycle
fun mem2() = V()
class Ctx { fun V.inside(p: Any = mem()) {} ; val V.pin: Any get() = mem() }
                               // ^^^^^ K10001 initializer-into-cycle
                                                                  // ^^^^^ K10001 initializer-into-cycle
var V.assigned: V
    get() = this
    set(q) { println(q + this@assigned) }
                  // ^^^^^^^^^^^^^^^^^ K10001 initializer-into-cycle
