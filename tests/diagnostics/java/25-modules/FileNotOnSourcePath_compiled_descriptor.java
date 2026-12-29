//! module-source-path: none
//! tests: J25047 compiled-descriptor
//! verdict: javac 27.0.1.1 reject h=6830bd84cdbac3df compiler.err.file.sb.on.source.or.patch.path.for.module@9:1 compiler.err.file.sb.on.source.or.patch.path.for.module@11:1
// ===== file: sourcepath/r/Unused.java =====
package r;

class Unused { }
// ===== file: m/module-info.java =====
module m { }
// ===== file: m/q/B.java =====
package q;
//~^ J25047 compiled-descriptor

class B { }
