//! tests: J25001 requires-platform-module-without-jdk
//! workspace-classpath: no-jdk
//! compilation: J33062
//! verdict: javac 27.0.1.1 accept h=ac0cd94f46673b2c
// ===== file: m/module-info.java =====
module m { requires java.sql; }
