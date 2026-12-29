//! tests: J06007 local-class-used-before-its-declaration
//! verdict: javac 27.0.1.1 reject h=80322e76691fea99 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:27
// A local class is in scope from its declaration to the end of its block
// (JLS 6.3), so the method body declaring it names no class of its name
// before the declaration.
class Holders {
    Object early() {
        Object made = new Handler();
//~^ J06007 local-class-used-before-its-declaration
        class Handler {}
        return made;
    }

    Object late() {
        class Handler {}
        return new Handler();
    }
}
