//! tests: J06010 qualified-name-in-declaration
//! verdict: javac 27.0.1.1 reject h=0540844d148126a1 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@9:6
// ===== file: sourcepath/p/A.java =====
package q;

class A { }
// ===== file: BadSourceFileHeader.java =====
class BadSourceFileHeader {
    p.A a;
//~^ J06010 qualified-name-in-declaration
}
