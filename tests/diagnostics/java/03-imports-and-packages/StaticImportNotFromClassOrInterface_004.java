//! verdict: javac 27.0.1.1 reject h=3c74db725e9ab879 compiler.err.cant.resolve(-,kindname.class)@6:15
// ===== file: p/A.java =====
package p;
public class A {}
// ===== file: C.java =====
import static p.*;
//~^ J03006 static-on-demand-from-source-package
class C {}
