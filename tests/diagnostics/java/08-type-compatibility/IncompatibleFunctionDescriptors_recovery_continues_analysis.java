//! verdict: javac 27.0.1.1 reject h=236e132ee248ee68 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@6:20 compiler.err.prob.found.req(compiler.misc.incompatible.descs.in.functional.intf,-)@6:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:21
class IncompatibleFunctionDescriptorsRecovery {
    interface A { Integer get(); }
    interface B { String get(); }
    void f() {
        Object o = (A & B) () -> null;
//                         ^ J08023 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
