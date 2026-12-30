//! verdict: javac 27.0.1.1 reject h=885f2fad5b7b0c08 compiler.err.mod.not.allowed.here@3:24
// ===== file: m/module-info.java =====
@Deprecated final open module m {
//~^ J02010 modifier-on-open-module
}
