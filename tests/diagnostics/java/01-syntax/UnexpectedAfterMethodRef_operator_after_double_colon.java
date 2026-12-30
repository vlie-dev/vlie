//! verdict: javac 27.0.1.1 reject h=6a16a31a44c7a473 compiler.err.unexpected.mref@2:26 compiler.err.expected@2:31
class Foo { Runnable r = Baz::++; }
                           // ^^ J01034 operator-after-double-colon
//                       ^ J10006
