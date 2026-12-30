//! verdict: javac 27.0.1.1 reject h=56cfe24836b0f0dd compiler.err.already.defined.single.import@10:1
// ===== file: a/A.java =====
package a;
public class A { public static class T {} }
// ===== file: b/B.java =====
package b;
public class B { public static class T {} }
// ===== file: U.java =====
import a.A.T; //~ J50001
import static b.B.T; //~ J50001
//~^ J03003 static-import-of-a-type-a-single-type-import-binds
class U {}
