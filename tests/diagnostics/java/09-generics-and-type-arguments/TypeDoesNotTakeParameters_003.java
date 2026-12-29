//! varies: method return type position
//! verdict: javac 27.0.1.1 reject h=9eaba76658d9516a compiler.err.type.doesnt.take.params@3:31
class Plain {} class T { Plain<String> f() { return null; } }
                      // ^^^^^^^^^^^^^ J09005 source-non-generic-type
