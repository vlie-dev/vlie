//! options: --add-reads app=ALL-UNNAMED
//! verdict: javac 27.0.1.1 reject h=e7af6da6c1c3e409 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@7:12
// ===== file: app/module-info.java =====
module app {}
// ===== file: app/p/Use.java =====
package p;
import java.sql.Connection;
//~^ J04003 all-unnamed-unresolved-system-module
class Use { Connection c; }
