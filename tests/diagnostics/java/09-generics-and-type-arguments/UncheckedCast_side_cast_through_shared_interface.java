//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=44365da187232a20 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@16:40 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@21:27
// A side cast is unchecked when the operand's arguments at an interface both
// sides share don't imply the target's there, or when the two share no
// interface at all (javac's `sideCast`).
class SideCastsUnchecked<T, R> {
    interface Exec<T, R> {}

    interface MethodExec<T, R> extends Exec<T, R> {}

    interface UnsafeExec<T, R> extends Exec<T, R> {}

    interface Other<T> {}

    UnsafeExec<String, R> retarget(MethodExec<T, R> handle) {
        return (UnsafeExec<String, R>) handle;
        //~^ J09012 side-cast-through-shared-interface
    }

    Other<T> unrelated(MethodExec<T, R> handle) {
        return (Other<T>) handle;
        //~^ J09012 side-cast-through-shared-interface
    }
}
