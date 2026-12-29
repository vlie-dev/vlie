//! verdict: javac 27.0.1.1 reject h=3f65b745f339516d compiler.err.conflicting.exports.to.module@10:21 compiler.err.conflicting.opens.to.module@12:19
// ===== file: n/module-info.java =====
module n {}
// ===== file: m/p/A.java =====
package p; public class A {}
// ===== file: m/q/B.java =====
package q; public class B {}
// ===== file: m/module-info.java =====
module m {
    exports p to n, n;
    //~^ J25024 exports-target-twice
    opens q to n, n;
    //~^ J25024 opens-target-twice
}
