//! tests: J33064 output-directory-present
//! tests: J33011 module-source-path-present
//! class-output: none
//! options: -m example -d out
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc7355d0ba7d55eb
// ===== file: example/module-info.java =====
module example {
}
// ===== file: example/p/C.java =====
package p;

public class C {
}
