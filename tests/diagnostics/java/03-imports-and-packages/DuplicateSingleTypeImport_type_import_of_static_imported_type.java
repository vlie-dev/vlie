//! verdict: javac 27.0.1.1 reject h=6810669ad3cd7cc0 compiler.err.already.defined.static.single.import@10:1
// ===== file: a/A.java =====
package a;
public class A { public static class T {} }
// ===== file: b/B.java =====
package b;
public class B { public static class T {} }
// ===== file: U.java =====
import static b.B.T; //~ J50001
import a.A.T; //~ J50001
//~^ J03003 single-type-import-of-a-type-a-static-import-binds
class U {}
