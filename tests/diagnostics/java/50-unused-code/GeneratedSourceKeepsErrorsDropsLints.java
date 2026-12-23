//! tests: J50001 off-in-generated-source
//! verdict: javac 25.0.5 reject h=112e3c7bea3c8c52 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:20
// ===== file: src/main/java/p/Helper.java =====
package p;

public class Helper {}
// ===== file: target/generated-sources/annotations/q/Emitted.java =====
package q;

import p.Helper;

class Emitted {
    boolean flag = 1;
    //~^ J08001
}
