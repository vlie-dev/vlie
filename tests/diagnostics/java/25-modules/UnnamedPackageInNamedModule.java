//! verdict: javac 27.0.1.1 reject h=84bd41b1c04634a8 compiler.err.unnamed.pkg.not.allowed.named.modules@5:1
// ===== file: m/module-info.java =====
module m {}
// ===== file: m/Foo.java =====
class Foo {}
//~^ J25014 package-less-file-under-module-root
