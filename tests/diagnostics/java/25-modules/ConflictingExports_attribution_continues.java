//! tests: J25004 module-error-keeps-attribution
//! verdict: javac 27.0.1.1 reject h=ccb3175743b278dd compiler.err.conflicting.exports@6:13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:13
// ===== file: m/module-info.java =====
module m {
    exports p;
    exports p;
}
// ===== file: m/p/A.java =====
package p;

public class A {
    int x = "not an int";
//~^ J08001
}
