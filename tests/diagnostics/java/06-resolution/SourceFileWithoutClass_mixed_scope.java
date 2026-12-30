//! tests: J06010 mixed-compilation-scope
//! verdict: javac 27.0.1.1 reject h=1507d68f3bd6bb86 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@10:6 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@15:6
// ===== file: sourcepath/p/A.java =====
package q;

class A { }
// ===== file: a/First.java =====
// MODULE: :a ->
class First {
    p.A a;
}
// ===== file: b/Second.java =====
// MODULE: :b ->
class Second {
    p.A a;
//~^ J06010 mixed-compilation-scope
}
