//! verdict: javac 27.0.1.1 reject h=189d9f266825ae84 compiler.err.sealed.or.non.sealed.local.classes.not.allowed@4:9 compiler.err.sealed.or.non.sealed.local.classes.not.allowed@6:9
class Outer {
    void build() {
        sealed class Shape { }
//~^ J14029 sealed-local-class
        non-sealed class Part { }
//~^ J14029 non-sealed-local-class
    }
}
