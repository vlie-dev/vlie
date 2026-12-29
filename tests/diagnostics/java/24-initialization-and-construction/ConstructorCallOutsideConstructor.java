//! verdict: javac 27.0.1.1 reject h=c224fbf1d16e6906 compiler.err.call.must.only.appear.in.ctor@12:14 compiler.err.call.must.only.appear.in.ctor@17:13
class Base {
    Base() {}
}

class Derived extends Base {
    Derived() {
        super();
    }

    void method() {
        super();
//      ^ J24007 super-call-in-a-method
    }

    void other() {
        this();
//      ^ J24007 this-call-in-a-method
    }
}
