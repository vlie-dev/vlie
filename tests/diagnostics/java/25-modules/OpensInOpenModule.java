//! verdict: javac 27.0.1.1 reject h=d90186b1c9a7da38 compiler.err.no.opens.unless.strong@6:5
// ===== file: m/q/C.java =====
package q; public class C {}
// ===== file: m/module-info.java =====
open module m {
    opens q;
    //~^ J25026 opens-in-open-module
}
