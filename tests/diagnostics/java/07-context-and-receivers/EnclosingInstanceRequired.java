//! verdict: javac 27.0.1.1 reject h=97cc75f818a87072 compiler.err.non-static.cant.be.ref(-,kindname.variable)@2:60
class Outer { class Inner {} static Object make() { return new Inner(); } }
                                                        // ^^^^^^^^^^^ J07002 new-inner-in-static-method
