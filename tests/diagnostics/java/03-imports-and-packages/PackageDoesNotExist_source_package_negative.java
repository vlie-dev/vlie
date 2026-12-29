//! tests: J03002 existing-source-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=07ef00c5a67121a8
// ===== file: p/A.java =====
package p;
public class A {}
// ===== file: C.java =====
import p.*;
class C { A a; }
