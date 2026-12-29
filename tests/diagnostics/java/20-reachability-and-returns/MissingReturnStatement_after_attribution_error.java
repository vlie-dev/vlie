//! tests: J20003 flow-after-attribution-error
//! verdict: javac 27.0.1.1 reject h=a07b854b522727c6 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@5:17 compiler.err.missing.ret.stmt@8:5
class T {
    int f(String s) {
        int x = s;
//              ^ J08001 local-initializer
        if (x > 0) return 1;
    }
//~^ J20003
}
