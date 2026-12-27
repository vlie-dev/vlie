//! tests: K17001 rejected-invoke-extension-wins
//! verdict: kotlinc 2.4.20 reject h=e1592e81f2884bc0 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@21:31 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@23:41 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@26:29 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@28:32 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@30:29 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@32:34 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@35:9 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@44:27 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@50:31 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@56:28
// A call of a callable value that a member property holds needs a stable
// property for a null check or type test to make it callable. A rejected
// property candidate that yields to an applicable extension reports nothing.
class Runner {
    operator fun invoke() {}
}

class C {
    var callback: (() -> Unit)? = null
    val fixed: (() -> Unit)? = null
    val getter: (() -> Unit)?
        get() = null
    val delegated: (() -> Unit)? by lazy { null }
    var runner: Runner? = null
    var anyRunner: Any = Runner()
    var anyFn: Any = {}

    fun g() {
        if (callback != null) callback()
                           // ^ K17001 implicit-invoke
        if (this.callback != null) this.callback()
                                // ^ K17001 implicit-invoke
        if (fixed != null) fixed()
        if (getter != null) getter()
                         // ^ K17002 implicit-invoke
        if (delegated != null) delegated()
                            // ^ K17003 implicit-invoke
        if (runner != null) runner()
                         // ^ K17001 implicit-invoke
        if (anyRunner is Runner) anyRunner()
                              // ^ K17001 implicit-invoke
        anyFn as () -> Unit
        anyFn()
     // ^ K17001 implicit-invoke
    }
}

open class D {
    open val hook: (() -> Unit)? = null

    fun g() {
        if (hook != null) hook()
                       // ^ K17004 implicit-invoke
    }
}

fun qualified(c: C) {
    if (c.callback != null) c.callback()
                         // ^ K17001 implicit-invoke
    if (c.fixed != null) c.fixed()
}

fun binaryPair(p: Pair<(() -> Unit)?, Int>) {
    if (p.first != null) p.first()
                      // ^ K17007 implicit-invoke
}

class WithExt(var f: (() -> Unit)? = null)
fun WithExt.f(n: Int): Int = n

fun extensionWins(w: WithExt): Int = if (w.f != null) w.f(1) else 0
