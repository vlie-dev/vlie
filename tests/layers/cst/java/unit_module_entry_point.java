//! cst: both
// ===== file: module-info.java =====
@Deprecated open module com.example { requires transitive java.base; exports a.b to c, d; opens e; uses f.G; provides f.G with h.I, j.K; }
// ===== file: m/n/module-info.java =====
@Deprecated open module com.example { requires transitive java.base; exports a.b to c, d; opens e; uses f.G; provides f.G with h.I, j.K; }
