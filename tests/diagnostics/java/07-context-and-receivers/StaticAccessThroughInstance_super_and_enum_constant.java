//! tests: J07007 through-super-or-enum-constant
//! xlint: static
//! verdict: javac 27.0.1.1 accept h=dc3922c85a4c8587 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@15:22 compiler.warn.static.not.qualified.by.type(-,kindname.method)@17:14 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@19:26 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@28:13 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@30:25
// A static field and method reached through `super` and `Sub.super`, which
// javac reads as values like `this`, and enum constants, static fields of
// their enum, reached through `this` and a parameter.
class Base {
    static int a = 12;

    static void m() {}
}

class Sub extends Base {
    void t() {
        int x = super.a;
        //~^ J07007 through-super-or-enum-constant
        super.m();
        //~^ J07007 through-super-or-enum-constant
        int z = Sub.super.a;
        //~^ J07007 through-super-or-enum-constant
    }
}

enum Level {
    ONE, TWO;

    void foo(Level other) {
        this.ONE.equals(this);
        //~^ J07007 through-super-or-enum-constant
        Object o = other.TWO;
        //~^ J07007 through-super-or-enum-constant
        Object p = Level.ONE;
        Object q = ONE;
    }
}
