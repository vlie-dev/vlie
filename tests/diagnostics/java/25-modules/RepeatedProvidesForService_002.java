//! verdict: javac 25.0.5 reject h=df2fd2e45d72f6ec compiler.err.repeated.provides.for.service@13:81
// ===== file: m/p/X.java =====
package p; public interface X {}
// ===== file: m/p/Y.java =====
package p; public interface Y {}
// ===== file: m/p/I1.java =====
package p; public class I1 implements X {}
// ===== file: m/p/I2.java =====
package p; public class I2 implements Y {}
// ===== file: m/p/I3.java =====
package p; public class I3 implements X {}
// ===== file: m/module-info.java =====
module m { exports p; provides p.X with p.I1; provides p.Y with p.I2; provides p.X with p.I3; }
                                                                   // ^^^^^^^^^^^^^^^^^^^^^^^ J25009 two-provides-one-service
