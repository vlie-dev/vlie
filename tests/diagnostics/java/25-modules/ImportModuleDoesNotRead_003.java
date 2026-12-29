//! tests: J25012 module-required
//! expect: none
//! verdict: javac 27.0.1.1 accept h=409075d1144cf01e
// ===== file: b/module-info.java =====
module b {}
// ===== file: a/module-info.java =====
module a { requires b; }
// ===== file: a/p/C.java =====
package p;
import module b;
class C {}
