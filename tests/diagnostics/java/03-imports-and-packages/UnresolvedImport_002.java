//! verdict: javac 27.0.1.1 reject h=455917372b8f640a compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@6:9
// ===== file: p/A.java =====
package p;
public class A {}
// ===== file: C.java =====
import p.Nope;
//~^ J03001 missing-type-in-source-package
class C {}
