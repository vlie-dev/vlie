//! source: 9
//! compilation: J33009
//! tests: J04010 source-at-java-9
//! verdict: javac 25.0.5 reject h=8ff339c51a54d1e2 compiler.warn.source.no.system.modules.path(compiler.misc.source.no.system.modules.path.with.target,-)@0:0 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@8:20
// ===== file: Use.java =====
// At Java 9 the module system applies, so the unnamed module can't see
// the package java.base doesn't export.
import jdk.internal.misc.Unsafe;
//~^ J04010 source-at-java-9

class Use {
    Unsafe unsafe;
}
