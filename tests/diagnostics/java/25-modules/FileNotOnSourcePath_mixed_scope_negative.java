//! tests: J25047 mixed-compilation-scope
//! expect: none
//! verdict: javac 27.0.1.1 reject h=ed370474c5df2126 compiler.err.file.sb.on.source.or.patch.path.for.module@10:1 compiler.err.file.sb.on.source.or.patch.path.for.module@12:1
// ===== file: sourcepath/r/Unused.java =====
package r;

class Unused { }
// ===== file: module-info.java =====
// MODULE: :app
module m { }
// ===== file: q/B.java =====
package q;

class B { }
