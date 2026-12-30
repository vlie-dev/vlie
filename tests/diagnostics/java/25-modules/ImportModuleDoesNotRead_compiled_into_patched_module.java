//! source: 25
//! tests: J25012 source-patched-into-java-base
//! verdict: javac 25.0.5 reject h=8308d1147e91d3fc compiler.err.import.module.does.not.read@9:1 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@12:12
// A source patched into java.base sees its unexported packages and reads no
// other module.
// ===== file: patchmodule/java.base/sun/nio/ch/Extra.java =====
package sun.nio.ch;

import module java.sql;
//~^ J25012 source-patched-into-java-base
import sun.nio.ch.DirectBuffer;
import java.sql.Connection;
//~^ J04003 source-compiled-into-patched-module

class Extra {
    DirectBuffer buffer;
    Connection connection;
}
