//! verdict: javac 27.0.1.1 reject h=8fbaa8ecd56ccadd compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@9:10
// Under JLS 9.2, an interface does not inherit `protected Object.clone()` or
// `protected Object.finalize()`, so calling `clone()` on an interface that
// declares no `clone()` method is unresolved (`J06005`).
interface BareInterface {}

class UnresolvedMethod_interface_bare_clone {
    void test(BareInterface b) throws Exception {
        b.clone();
     // ^^^^^^^^^ J06005 method-missing-on-source-type
    }
}
