//! options: --add-reads b=c
//! tests: J04003 add-reads-of-another-module
//! verdict: javac 27.0.1.1 reject h=46324b0e6cb7570f compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@24:8
// ===== file: a/module-info.java =====
module a {
    exports pkga;
}
// ===== file: a/pkga/A.java =====
package pkga;

public class A {}
// ===== file: c/module-info.java =====
module c {}
// ===== file: c/pkgc/C.java =====
package pkgc;

public class C {}
// ===== file: b/module-info.java =====
// `--add-reads b=c` makes `b` read `c`, not `a`, which owns the import.
module b {}
// ===== file: b/pkgb/B.java =====
package pkgb;

import pkga.A;
//~^ J04003 add-reads-of-another-module

public class B {
    A a;
}
