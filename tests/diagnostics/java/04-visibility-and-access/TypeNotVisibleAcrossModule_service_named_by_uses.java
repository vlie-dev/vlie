//! tests: J04002 qualified-service-of-package-not-exported
//! verdict: javac 27.0.1.1 reject h=84f9221eb266760f compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported,-)@6:17
// ===== file: m/module-info.java =====
// Module `m` reads `java.base`, which doesn't export `sun.nio.ch` to it.
module m {
    uses sun.nio.ch.DirectBuffer;
    //~^ J04002 qualified-service-of-package-not-exported
}
