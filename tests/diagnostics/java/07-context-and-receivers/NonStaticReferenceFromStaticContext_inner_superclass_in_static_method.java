//! verdict: javac 25.0.5 reject h=6ece12e9219a473d compiler.err.non-static.cant.be.ref(-,kindname.variable)@8:9
class Base {
    class Nested { }
}

class Sub extends Base {
    static void make() {
        class Part extends Base.Nested { }
//~^ J07001 inner-superclass-across-static-method
    }
}
