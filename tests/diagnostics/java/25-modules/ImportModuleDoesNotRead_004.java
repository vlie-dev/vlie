//! verdict: javac 27.0.1.1 reject h=7123488aad3a71a0 compiler.err.import.module.does.not.read@16:1
// ===== file: c/module-info.java =====
module c { exports r; }
// ===== file: c/r/C.java =====
package r;
public class C {}
// ===== file: b/module-info.java =====
module b { requires c; exports q; }
// ===== file: b/q/B.java =====
package q;
public class B {}
// ===== file: a/module-info.java =====
module a { requires b; }
// ===== file: a/p/A.java =====
package p;
import module c;
//~^ J25012 non-transitive-chain
class A {}
