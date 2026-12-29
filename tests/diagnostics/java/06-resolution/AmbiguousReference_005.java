//! verdict: javac 27.0.1.1 reject h=8b9d48c4152b652b compiler.err.ref.ambiguous@8:42
// ===== file: q/String.java =====
package q;
public class String {}
// ===== file: p/Use.java =====
package p;
import q.*;
class Use { Object f(Object o) { return (String) o; } }
//                                      ^^^^^^^^^^ J06003 on-demand-type-beside-java-lang
