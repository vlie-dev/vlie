//! verdict: javac 25.0.5 reject h=3c949702b4c4ec0e compiler.err.type.doesnt.take.params@2:40
class Simple {} class T { void f(Simple<String> s) {} }
                              // ^^^^^^^^^^^^^^ J09005 source-non-generic-type
