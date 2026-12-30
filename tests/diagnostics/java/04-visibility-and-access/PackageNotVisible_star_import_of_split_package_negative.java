//! tests: J04003 star-import-of-package-two-modules-hold
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5785e2bac6934861
// ===== file: a/module-info.java =====
// Modules `a` and `b` both hold package `p`. `c` reads `b` alone and `d`
// reads `a` alone, so each star import names the copy its module reads,
// whichever of the two the module graph meets first.
module a {
    exports p;
}
// ===== file: a/p/A.java =====
package p;

public class A {}
// ===== file: b/module-info.java =====
module b {
    exports p;
}
// ===== file: b/p/B.java =====
package p;

public class B {}
// ===== file: c/module-info.java =====
module c {
    requires b;
}
// ===== file: c/c/C.java =====
package c;

import p.*;

public class C {
    B b;
}
// ===== file: d/module-info.java =====
module d {
    requires a;
}
// ===== file: d/d/D.java =====
package d;

import p.*;

public class D {
    A a;
}
