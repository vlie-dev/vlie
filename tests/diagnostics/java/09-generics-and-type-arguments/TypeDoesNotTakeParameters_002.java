//! varies: method parameter type position
//! verdict: javac 27.0.1.1 reject h=3c949702b4c4ec0e compiler.err.type.doesnt.take.params@3:40
class Simple {} class T { void f(Simple<String> s) {} }
                              // ^^^^^^^^^^^^^^ J09005 source-non-generic-type
