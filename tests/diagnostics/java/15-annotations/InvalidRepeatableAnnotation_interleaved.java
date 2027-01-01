//! verdict: javac 27.0.1.1 reject h=4356330d8a952ec3 compiler.err.duplicate.annotation.missing.container@6:5 compiler.err.duplicate.annotation.missing.container@7:5 compiler.err.duplicate.annotation.missing.container@8:5 compiler.err.duplicate.annotation.missing.container@11:24
class Holder {
    @interface First {}
    @interface Second {}
    @First @Second
    @First //~ J15006
    @Second //~ J15006
    @First //~ J15006
    int field;
    @First @Second int other;
    <T> @Second @First @Second T method() { return null; }
    //~^ J15006
}
