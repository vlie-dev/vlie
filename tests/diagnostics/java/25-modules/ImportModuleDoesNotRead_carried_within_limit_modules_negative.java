//! options: --limit-modules java.sql
//! tests: J25012 carried-module-within-limit-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c148836c680ac250
// ===== file: m/module-info.java =====
module m {
    requires java.sql;
}
// ===== file: m/p/C.java =====
package p;

import module java.sql;
import module java.logging;

class C {}
