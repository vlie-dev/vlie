//! verdict: javac 27.0.1.1 reject h=f29a273958a37982 compiler.err.already.defined(-,kindname.class)@4:5
class Outer {
    class Inner {}
    class Inner {}
//  ^^^^^^^^^^^ J05002 two-member-types
}
