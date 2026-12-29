//! verdict: javac 27.0.1.1 reject h=258c3e48cfbc9624 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.mref,-)@7:14
import java.util.function.Supplier;

class MethodReferenceArityMismatchBinary {
    void take(Supplier<String> s) {}
    void f() {
        take(String::substring);
//           ^ J08034 binary-overloaded-method
    }
}
