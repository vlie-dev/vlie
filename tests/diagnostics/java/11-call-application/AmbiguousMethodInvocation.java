//! verdict: javac 27.0.1.1 reject h=a59c2857f0f783cd compiler.err.ref.ambiguous@2:88
class A {} class B {} class T { static void f(A a) {} static void f(B b) {} void g() { f(null); } }
                                                                                    // ^^^^^^^ J11006 null-argument
