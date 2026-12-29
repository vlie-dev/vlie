//! verdict: javac 27.0.1.1 reject h=e435e866d42edb31 compiler.err.class.not.allowed@2:25
class T { void f() { l: class C {} } }
//                      ^^^^^^^^^^ J01075 class-as-labeled-body
