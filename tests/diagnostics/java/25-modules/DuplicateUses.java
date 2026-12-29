//! verdict: javac 27.0.1.1 reject h=10e8b59ce75cb01c compiler.err.duplicate.uses@5:33
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/module-info.java =====
module m { exports p; uses p.S; uses p.S; }
                             // ^^^^^^^^^ J25008 same-service-twice
