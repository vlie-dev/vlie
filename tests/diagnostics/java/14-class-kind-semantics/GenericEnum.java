//! verdict: javac 27.0.1.1 reject h=a64053fcd83735af compiler.err.enum.cant.be.generic@3:16
class Colors {
    enum Shade<T> { LIGHT, DARK }
//~^ J14028 enum-with-type-parameters
}
