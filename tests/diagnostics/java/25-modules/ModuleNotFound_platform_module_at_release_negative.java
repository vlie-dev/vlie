//! release: 11
//! tests: J25001 requires-platform-module-in-release
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f268043b0b362154
// ===== file: m/module-info.java =====
module m { requires java.net.http; }
