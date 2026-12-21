//! verdict: javac 25.0.5 reject h=b03c44ab16478675 compiler.err.class.not.allowed@2:32
class T { void f() { if (true) class C {} } }
                            // ^^^^^^^^^^ J01075 class-as-if-body
