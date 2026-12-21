//! verdict: javac 25.0.5 reject h=bf2daf8822ce9394 compiler.err.unexpected.mref@2:26 compiler.err.expected@2:31
class Foo { Runnable r = Baz::++; }
                           // ^^ J01034 operator-after-double-colon
//~^^ J06004
