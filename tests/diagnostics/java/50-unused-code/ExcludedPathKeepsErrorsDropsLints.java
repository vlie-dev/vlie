//! tests: J50001 off-in-excluded-file
//! lint-exclude: src/test/**
//! verdict: javac 27.0.1.1 reject h=05089e9a7efd2734 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:20
// ===== file: src/main/java/p/Helper.java =====
package p;

public class Helper {}
// ===== file: src/test/java/q/Excluded.java =====
package q;

import p.Helper;

class Excluded {
    boolean flag = 1;
    //~^ J08001
}
