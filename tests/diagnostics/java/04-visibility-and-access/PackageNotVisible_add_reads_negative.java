//! options: --add-reads b=a
//! tests: J04003 owner-read-by-add-reads
//! expect: none
//! verdict: javac 27.0.1.1 accept h=28decb631f47506b
// ===== file: a/module-info.java =====
module a {
    exports pkga;
}
// ===== file: a/pkga/A.java =====
package pkga;

public class A {}
// ===== file: b/module-info.java =====
// `b` doesn't require `a`, but `--add-reads b=a` makes it read `a`.
module b {}
// ===== file: b/pkgb/B.java =====
package pkgb;

import pkga.A;

public class B {
    A a;
}
