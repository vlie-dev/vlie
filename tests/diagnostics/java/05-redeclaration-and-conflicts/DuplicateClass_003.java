//! verdict: javac 25.0.5 reject h=e92c5baedce4f470 compiler.err.class.public.should.be.in.file(-,kindname.interface)@4:8 compiler.err.duplicate.class@7:1
// ===== file: I1.java =====
package util;
public interface Handler {}
// ===== file: I2.java =====
package util;
interface Handler { void handle(); }
//~^ J05001 two-files-one-module
