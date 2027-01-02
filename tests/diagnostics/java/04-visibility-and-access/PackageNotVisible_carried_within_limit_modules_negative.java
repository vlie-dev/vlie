//! options: --limit-modules java.sql
//! tests: J04003 carried-module-within-limit-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1b88b61f96086a1f
// ===== file: m/module-info.java =====
module m {
    requires java.sql;
}
// ===== file: m/p/Use.java =====
package p;

import java.sql.Connection;
import java.util.logging.Logger;

class Use {
    Connection connection;
    Logger logger;
}
