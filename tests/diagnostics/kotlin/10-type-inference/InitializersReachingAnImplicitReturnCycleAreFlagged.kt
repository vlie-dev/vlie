// A call outside a function body: a property's initializer or accessor, an
// `init` block, whose brace reports like any other block's, and the default
// value of a parameter.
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
object Single {
    val inObject = a()
                // ^^^ K10001 initializer-into-cycle
}
