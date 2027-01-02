//! tests: J08001 nonthrowable-local-class
//! verdict: javac 27.0.1.1 reject h=a769eaf25fc4e5a0 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:16
class CatchLocal {
    void f() {
        class Local {}
        try {}
        catch (Local | RuntimeException e) {}
//~^ J08001 nonthrowable-local-class
    }
}
