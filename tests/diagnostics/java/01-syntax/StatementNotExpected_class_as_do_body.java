//! verdict: javac 27.0.1.1 reject h=3336af483af95e99 compiler.err.class.not.allowed@2:25
class T { void f() { do class C {} while (true); } }
//                      ^^^^^^^^^^ J01075 class-as-do-body
