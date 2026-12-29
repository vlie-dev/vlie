//! tests: J07007 static-member-through-an-expression
//! xlint: static
//! verdict: javac 27.0.1.1 accept h=321541c6c00bddf2 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@10:13 compiler.warn.static.not.qualified.by.type(-,kindname.method)@12:14 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@14:33
class Counter {
    static int total;

    static void reset() {}

    void run(Counter other) {
        this.total = 1;
        //~^ J07007 static-member-through-an-expression
        other.reset();
        //~^ J07007 static-member-through-an-expression
        int seen = new Counter().total;
        //~^ J07007 static-member-through-an-expression
    }
}
