//! verdict: javac 25.0.5 reject h=bc3289a738b3b6f5 compiler.err.invalid.mref(-,kindname.method)@2:26 compiler.err.expected@2:31
class Foo { Runnable r = Foo::; }
                           // ^ J01034 nothing-after-double-colon
