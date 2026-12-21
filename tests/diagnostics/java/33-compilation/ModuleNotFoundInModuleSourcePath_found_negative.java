//! tests: J33012 module-option-names-a-module-on-the-path
//! options: -m m1
//! expect: none
//! verdict: javac 25.0.5 accept h=fe248262c23fe973 compiler.warn.poor.choice.for.module.name@6:8
// ===== file: m1/module-info.java =====
module m1 {
}
// ===== file: m1/p/C.java =====
package p;

public class C {
}
