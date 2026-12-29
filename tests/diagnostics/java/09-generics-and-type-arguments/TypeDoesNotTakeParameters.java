//! verdict: javac 27.0.1.1 reject h=e2528e3cd6fc7de7 compiler.err.type.doesnt.take.params@2:31
class Plain {} class T { Plain<Integer> p; }
                      // ^^^^^^^^^^^^^^ J09005 source-non-generic-type
