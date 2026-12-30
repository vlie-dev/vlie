//! verdict: javac 27.0.1.1 reject h=6b9603e1827dff74 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported,-)@6:15
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/p/C.java =====
package p;
import sun.nio.ch.DirectBuffer;
//~^ J04002 platform-package-not-exported
class C { DirectBuffer b; }
