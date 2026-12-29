//! verdict: javac 27.0.1.1 reject h=1dd63905f9c214f3 compiler.err.var.might.not.have.been.initialized@7:16
// `target::hashCode` evaluates `target` where the reference appears
// (JLS 15.13.3), so it reads a local never assigned.
class VariableMightNotBeInitialized_method_reference_receiver {
    Runnable f() {
        Object target;
        return target::hashCode;
//             ^ J21001 method-reference-receiver-unassigned
    }
}
