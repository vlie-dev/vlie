//! release: 9
//! verdict: javac 27.0.1.1 reject h=1781274e3a78456e compiler.err.module.not.found@4:29
// ===== file: m/module-info.java =====
module m { requires java.net.http; } //~ J25001 requires-platform-module-outside-release
