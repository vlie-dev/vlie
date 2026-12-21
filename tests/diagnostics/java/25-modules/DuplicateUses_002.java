//! verdict: javac 25.0.5 reject h=006ecbe19a8f1a3c compiler.err.duplicate.uses@7:43
// ===== file: m/p/A.java =====
package p; public interface A {}
// ===== file: m/p/B.java =====
package p; public interface B {}
// ===== file: m/module-info.java =====
module m { exports p; uses p.A; uses p.B; uses p.A; }
                                       // ^^^^^^^^^ J25008 same-service-twice
