//! tests: J01073 name
//! varies: the name doesn't resolve, which javac's log drops at that position
//! verdict: javac 27.0.1.1 reject h=790c55ac17c2126b compiler.err.not.stmt@6:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:17
class T {
    void f() {
        missing;
//      ^ J01073 name
        int x = missing;
        //~^ J06004 undeclared-name
    }
}
