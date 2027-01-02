//! options: --add-reads a=z
//! tests: J04003 add-reads-target-requires-the-owner
//! verdict: javac 27.0.1.1 reject h=054e9fb977d6f12b compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@14:12
// `a` reads `z`, which requires `java.sql` and not transitively.
// ===== file: a/module-info.java =====
module a {}
// ===== file: z/module-info.java =====
module z {
    requires java.sql;
}
// ===== file: a/pa/Use.java =====
package pa;

import java.sql.Connection;
//~^ J04003 add-reads-target-requires-the-owner

class Use {
    Connection connection;
}
