//! verdict: javac 25.0.5 reject h=2133e9bbabecff52 compiler.err.non-static.cant.be.ref(-,kindname.variable)@2:47
class A { int value; static int h() { int v = value; return v; } }
                                           // ^^^^^ J07001 instance-field-in-static-method
