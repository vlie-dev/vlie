//! tests: J50002 suppressed-by-all
//! enable: J50002
//! xlint: divzero
//! verdict: javac 27.0.1.1 reject h=59f193c5632c6e4a compiler.warn.div.zero@9:20 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@15:19 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:19
class SuppressWarningsAll_java {
    @SuppressWarnings("all")
    int suppressesAdvisoryButKeepsJavacMirror(int x) {
        int unused = 1;
        return x / 0;
        //         ^ J32002
    }

    @SuppressWarnings("all")
    void keepsHardErrorUnderAll() {
        int bad = "text";
        //        ^^^^^^ J08001
    }

    @SuppressWarnings({"unused", "UnusedVariable", "PMD", "java:S1481"})
    void keepsHardErrorUnderDeclaredForeignNames() {
        int bad = "text";
        //        ^^^^^^ J08001
    }

    void unsuppressedOutsideScope() {
        int unused = 2;
        //  ^^^^^^ J50002
    }
}
