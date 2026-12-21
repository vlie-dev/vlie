//! verdict: javac 25.0.5 reject h=3e493dbe2f972705 compiler.err.mod.not.allowed.here@4:5
// ===== file: m/module-info.java =====
module m {
    requires static java.base;
    //~^ J25027 static-java-base
}
