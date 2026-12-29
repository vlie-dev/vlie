//! verdict: javac 27.0.1.1 reject h=f58cab3d4e31fed8 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@4:9 compiler.err.not.stmt@4:11
class A {
    void m() {
        x + 1; //~ J01073 names-an-unresolved-variable
//~^ J06004 undeclared-name
    }
}
