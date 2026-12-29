//! verdict: javac 27.0.1.1 reject h=02c0eb4e864992a9 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@6:12
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/p/C.java =====
package p;
import java.sql.Connection;
//~^ J04003 platform-module-not-read
class C { Connection c; }
