//! tests: J09012 side-cast-through-shared-interface
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=f86cc5ba66f6e935
// A cast between two unrelated interfaces is checked when, at every
// interface the target extends that the operand's class implements, the
// operand's arguments imply the target's (javac's `sideCast`): micronaut's
// `(UnsafeExecutionHandle<T, R>) methodExecutionHandle` of a
// `MethodExecutionHandle<T, R>`, both an `ExecutionHandle<T, R>`.
class SideCasts<T, R> {
    interface Exec<T, R> {}

    interface MethodRef<T, R> {}

    interface MethodExec<T, R> extends Exec<T, R>, MethodRef<T, R> {}

    interface UnsafeExec<T, R> extends Exec<T, R> {}

    static class Handle<T, R> implements Exec<T, R> {}

    MethodExec<T, R> handle;

    UnsafeExec<T, R> unsafe() {
        return (UnsafeExec<T, R>) handle;
    }

    MethodExec<T, R> back(UnsafeExec<T, R> unsafe) {
        return (MethodExec<T, R>) unsafe;
    }

    UnsafeExec<T, R> fromClass(Handle<T, R> handle) {
        return (UnsafeExec<T, R>) handle;
    }

    Handle<T, R> toClass(UnsafeExec<T, R> unsafe) {
        return (Handle<T, R>) unsafe;
    }
}
