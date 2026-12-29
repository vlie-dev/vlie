//! tests: J06010 same-package-simple-name
//! tests: J06010 declaration-before-body
//! tests: J06010 once-per-file
//! verdict: javac 27.0.1.1 reject h=434c52e08a5345bb compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@17:5
// ===== file: sourcepath/p/A.java =====
package q;

class A { }
// ===== file: p/Main.java =====
package p;

class Main {
    void m() {
        Object o = new A();
    }

    A first;
//~^ J06010 declaration-before-body
    java.util.List<A> second;
}
