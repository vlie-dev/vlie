//! verdict: javac 27.0.1.1 reject h=65ba4cde2df79353 compiler.err.repeated.modifier@2:20
class Foo { static static int x = 0; }
                // ^^^^^^ J02008 repeated-on-field
