//! verdict: javac 27.0.1.1 reject h=7316ea88f6294389 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@4:14
class P {
    void f(int i) {
        i += "a";
//      ^^^^^^^^ J08001 compound-string-to-number
    }
}
