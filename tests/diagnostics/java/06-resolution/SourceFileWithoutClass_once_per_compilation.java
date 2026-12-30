//! tests: J06010 once-per-compilation
//! expect: none
//! verdict: javac 27.0.1.1 reject h=e1384e1b7971f6e7 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@10:6
// ===== file: sourcepath/p/A.java =====
package q;

class A { }
// ===== file: First.java =====
class First {
    p.A a;
}
// ===== file: Second.java =====
class Second {
    p.A a;
}
