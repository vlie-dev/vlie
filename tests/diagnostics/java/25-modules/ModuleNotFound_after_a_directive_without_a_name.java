//! verdict: javac 27.0.1.1 reject h=980a1834d27e0c8e compiler.err.expected@5:13 compiler.err.module.not.found@5:14 compiler.err.module.not.found@7:21
// A directive without its name requires no module; the one after it does.
// ===== file: m/module-info.java =====
module m {
    requires ;
//          ^ J01006
    requires missing.one;
//  ^ J25001 after-a-directive-without-a-name
}
