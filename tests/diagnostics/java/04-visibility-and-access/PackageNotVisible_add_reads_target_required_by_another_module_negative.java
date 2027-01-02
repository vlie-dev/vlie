//! options: --add-reads a=java.sql
//! tests: J04003 add-reads-target-required-by-another-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=37fd1259032ef51b
// `--add-reads` resolves no module, and `z` resolves `java.sql`.
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/pa/Use.java =====
package pa;

import java.sql.Connection;

class Use {
    Connection connection;
}
// ===== file: z/module-info.java =====
module z {
    requires java.sql;
}
