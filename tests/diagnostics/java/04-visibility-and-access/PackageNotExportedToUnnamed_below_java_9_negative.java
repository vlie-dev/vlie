//! source: 8
//! compilation: J33005 J33006 J33007 J33008
//! tests: J04010 source-below-java-9
//! verdict: javac 25.0.5 accept h=cb2b05032198bb1f compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.source.no.bootclasspath(compiler.misc.source.no.bootclasspath.with.target,-)@0:0
// ===== file: Use.java =====
// Below Java 9 there is no module system, so javac compiles the import of
// a package java.base doesn't export.
import jdk.internal.misc.Unsafe;

class Use {
    Unsafe unsafe;
}
