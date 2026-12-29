//! tests: K10004 safe-call-invariant-disagreement
//! tests: K10005 safe-call-outside-bound
//! no-stdlib-modules: commonMain
//! tests: K10004 safe-call-forwarded-bound
//! verdict: kotlinc 2.4.20 reject h=d12ff7d215708771 CANNOT_INFER_PARAMETER_TYPE@44:14 ARGUMENT_TYPE_MISMATCH@44:19 ARGUMENT_TYPE_MISMATCH@48:26
// ===== file: p/Session.kt =====
// MODULE: commonMain
package p

interface Note
interface Other
interface Later<out R>
class Box<V>

open class Protocol {
    fun <T : Note> bind(handler: (T) -> Unit) {}
    fun <T : Note> bindLater(name: String, handler: (note: T) -> Later<Unit>) {}
    fun <T : Note> hold(box: Box<T>) {}
    fun <T : Note> pair(first: Box<T>, second: Box<T>) {}
}

class Session : Protocol()
// ===== file: p/Dispatch.kt =====
// MODULE: nativeMain -> refines:commonMain
package p

// The forwarding function's type parameter is the callee's argument.
fun <T : Note> dispatch(session: Session?, handler: (T) -> Unit) {
    session?.bind(handler)
}

fun <T : Note> dispatchLater(session: Session?, handler: (T) -> Later<Unit>) {
    session?.bindLater("name", handler)
}

// A callback's parameter is contravariant, so the callee's argument can be a
// subtype of both bounds.
fun <T : Other> dispatchOther(session: Session?, handler: (T) -> Unit) {
    session?.bind(handler)
}

// An invariant argument fixes the callee's argument to one type.
fun <T : Other> outsideBound(session: Session?, box: Box<T>) {
    session?.hold(box) //~ K10005 safe-call-outside-bound
}

fun <T : Note, U : Note> twoArguments(session: Session?, first: Box<T>, second: Box<U>) {
    session?.pair(first, second) //~ K10004 safe-call-invariant-disagreement
}
