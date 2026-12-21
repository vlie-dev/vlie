//! verdict: javac 25.0.5 reject h=ef7275948f031e48 compiler.err.expected@2:18
class Foo { int x >> = 5; }
               // ^^ J01049 operator-after-name
