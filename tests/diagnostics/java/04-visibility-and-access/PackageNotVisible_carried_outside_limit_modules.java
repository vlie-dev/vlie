//! options: --limit-modules java.base --add-modules java.sql
//! tests: J04003 carried-module-outside-limit-modules
//! verdict: javac 27.0.1.1 reject h=37ebd73014f488ac compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@13:17
// `java.sql` requires `java.logging` transitively, which the limit hides.
// ===== file: m/module-info.java =====
module m {
    requires java.sql;
}
// ===== file: m/p/Use.java =====
package p;

import java.sql.Connection;
import java.util.logging.Logger;
//~^ J04003 carried-module-outside-limit-modules

class Use {
    Connection connection;
    Logger logger;
}
