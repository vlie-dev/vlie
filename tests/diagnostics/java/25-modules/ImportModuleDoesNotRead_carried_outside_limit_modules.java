//! options: --limit-modules java.base --add-modules java.sql
//! tests: J25012 carried-module-outside-limit-modules
//! verdict: javac 27.0.1.1 reject h=48217b442356e039 compiler.err.import.module.does.not.read@13:1
// `java.sql` requires `java.logging` transitively, which the limit hides.
// ===== file: m/module-info.java =====
module m {
    requires java.sql;
}
// ===== file: m/p/C.java =====
package p;

import module java.sql;
import module java.logging;
//~^ J25012 carried-module-outside-limit-modules

class C {}
