//! verdict: javac 25.0.5 reject h=1772a52e91b02f95 compiler.err.abstract.cant.be.instantiated@2:55
interface Runnable {} class T { void f() { Object o = new Runnable(); } }
                                                   // ^^^^^^^^^^^^^^ J14008 source-interface
