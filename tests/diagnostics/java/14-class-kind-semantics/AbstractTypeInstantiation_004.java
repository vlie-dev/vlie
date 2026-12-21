//! verdict: javac 25.0.5 reject h=225a6c7a4cae6907 compiler.err.abstract.cant.be.instantiated@2:33
class T { void f() { Object o = new Runnable(); } }
                             // ^^^^^^^^^^^^^^ J14008 jdk-interface
