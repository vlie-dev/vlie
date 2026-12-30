//! verdict: javac 27.0.1.1 reject h=d3c533b93d0c0347 compiler.err.non-static.cant.be.ref(-,kindname.variable)@2:42
class A { int n; static int f() { return n; } }
                                      // ^ J07001 instance-field-in-static-method
