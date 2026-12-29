//! verdict: javac 27.0.1.1 reject h=a43c8f3f8f4c3022 compiler.err.non-static.cant.be.ref(-,kindname.variable)@4:27
class Outer {
    static class Nested {
        Nested(Outer Outer.this) { }
//~^ J07001 receiver-of-static-nested-class-constructor
    }
}
