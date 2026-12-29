//! options: --add-modules java.sql --add-reads app=ALL-UNNAMED
//! tests: J04003 all-unnamed-resolved-system-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c8d95bf4a1e1dca6
// ===== file: app/module-info.java =====
module app {}
// ===== file: app/p/Use.java =====
package p;
import java.sql.Connection;
class Use { Connection c; }
